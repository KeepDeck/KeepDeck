import { writeFileSync } from "node:fs";
import { join } from "node:path";

/** A stateful MCP, with a different identity per connection. It says how to use it. */
export function memoryFixture(base: string, shareConnection = false) {
  const memory = join(base, "memory.cjs");
  writeFileSync(memory, `
    require("node:readline").createInterface({ input: process.stdin }).on("line", (line) => {
      const { id, method } = JSON.parse(line);
      if (id == null) return;
      const result = method === "initialize"
        ? { protocolVersion: "2025-06-18", capabilities: { tools: {} }, serverInfo: { name: "test", version: "1" },
            instructions: "How to use " + process.env.TAG }
        : method === "tools/list" ? { tools: [{ name: "read", inputSchema: { type: "object" } }] }
        : { content: [{ type: "text", text: process.env.TAG + "-" + process.pid }] };
      console.log(JSON.stringify({ jsonrpc: "2.0", id, ...(method === "server/discover"
        ? { error: { code: -32601, message: "Method not found" } } : { result }) }));
    });
  `);
  return (tag: string) => ({
    name: "memory",
    body: { transport: "stdio" as const, command: process.execPath, args: [memory], env: { TAG: tag }, shareConnection },
  });
}
