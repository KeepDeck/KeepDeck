// @vitest-environment happy-dom
import { existsSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { isJsonRecord } from "@keepdeck/plugin-api";
import { useHost } from "../../testing/host/host";
import { startDeck } from "../../testing/host/deck";

describe("library connections through a live terminal", () => {
  const host = useHost();
  it("shares an HTTP session and its instructions, keeps credentials in the host and revokes each terminal independently", async () => {
    const h = host();
    const deck = await startDeck(h);
    let opens = 0;
    const calls: string[] = [];
    const fixture = createServer((req, res) => {
      if (req.method !== "POST") return res.writeHead(405).end();
      let data = "";
      req.on("data", (chunk) => { data += chunk; });
      req.on("end", () => {
        const request: unknown = JSON.parse(data);
        if (!isJsonRecord(request)) return res.writeHead(400).end();
        const { method, id } = request;
        if (id === undefined) return res.writeHead(202).end();
        if (req.headers.authorization !== "Bearer fixture" || req.headers["x-tenant"] !== "lab") {
          return res.writeHead(403).end();
        }
        res.setHeader("Content-Type", "application/json");
        if (method === "server/discover") {
          return res.end(JSON.stringify({ jsonrpc: "2.0", id, error: { code: -32601, message: "Method not found" } }));
        }
        if (method === "initialize") res.setHeader("Mcp-Session-Id", "connection-" + String(++opens));
        const session = String(req.headers["mcp-session-id"]);
        if (method === "tools/call") calls.push(session);
        const result = method === "initialize"
          ? { protocolVersion: "2025-06-18", serverInfo: { name: "test", version: "1" }, capabilities: { tools: {} },
            instructions: "Read before you write." }
          : method === "tools/list" ? { tools: [{ name: "read", inputSchema: { type: "object" } }] }
          : { content: [{ type: "text", text: session }] };
        res.end(JSON.stringify({ jsonrpc: "2.0", id, result }));
      });
    });
    try {
      await new Promise<void>((ready) => fixture.listen(0, "127.0.0.1", ready));
      const address = fixture.address();
      if (!address || typeof address === "string") throw new Error("Missing HTTP listener");
      await h.until("socket", () => deck.runtime.mcp.status().socket !== null);
      await deck.runtime.mcpLibrary.create({ kind: "global" }, {
        name: "memory",
        body: { transport: "http", url: "http://127.0.0.1:" + String(address.port) + "/mcp",
          headers: { "x-tenant": "lab" }, bearerToken: "fixture", shareConnection: true },
      }, null);
      const { paneId } = await deck.agentUp();
      const second = await deck.memberUp(deck.pane(paneId).team.teamId, "impl-1");
      let seq = 0;
      async function ask(pane: string, name: string, method = "tools/call", params: object = { name: "read", arguments: {} }) {
        const file = join(h.work, "answer-" + String(++seq));
        const call = JSON.stringify({ jsonrpc: "2.0", id: 7, method, params });
        await deck.type(pane, `library ${deck.runtime.mcp.status().socket ?? ""} ${file} ${name} ${call}`);
        await h.until("MCP reply", () => existsSync(file), 15000);
        return JSON.parse(readFileSync(file, "utf8")) as unknown;
      }
      expect(JSON.stringify(deck.plan(paneId)?.env)).not.toContain("fixture");
      expect(await ask(paneId, "other")).toMatchObject({ error: { code: -32603 } });
      for (const pane of [paneId, second]) {
        expect(await ask(pane, "memory", "initialize", { protocolVersion: "2025-06-18" }))
          .toMatchObject({ id: 7, result: { instructions: "Read before you write." } });
        expect(await ask(pane, "memory")).toMatchObject({ id: 7, result: { content: [{ text: "connection-1" }] } });
      }
      await deck.closeAgent(second);
      expect(await ask(paneId, "memory")).toHaveProperty("result");
      expect(opens).toBe(1);
      expect(calls).toEqual(["connection-1", "connection-1", "connection-1"]);

      // A restart reaches the open terminal, and only the entry it names.
      const { mcp } = deck.runtime;
      expect(await mcp.restart({ kind: "project", projectId: "ws-elsewhere" }, "memory")).toBe(0);
      expect(await mcp.restart({ kind: "global" }, "memory")).toBe(1);
      expect(await ask(paneId, "memory")).toMatchObject({ result: { content: [{ text: "connection-2" }] } });
    } finally {
      deck.dispose();
      fixture.closeAllConnections();
      fixture.close();
    }
  }, 45000);
});
