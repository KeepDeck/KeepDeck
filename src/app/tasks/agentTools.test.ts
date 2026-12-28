import { createCommandRegistry } from "../commands/registry";
import { describe, expect, it } from "vitest";
import { readMcpReply, handleMcpLine } from "../../domain/mcp/protocol";
import { listOf, recordOf } from "../../testing/values.test-support";
import { registerTaskCommands } from "./taskCommands";

/**
 * What an agent reads of the board's tools before it calls one: each tool's
 * name, its description and its arguments, as `tools/list` gives them. The
 * file is committed (`agentTools.golden.txt`), so a change of any of these
 * texts is a line in a diff.
 */
describe("the board's tools, as an agent is shown them", () => {
  it("are what the golden file says", async () => {
    const registry = createCommandRegistry();
    const asked = () => Promise.reject(new Error("a list of tools asks no board"));
    registerTaskCommands(registry, { workspaces: () => [], doors: { read: asked, find: asked, intent: asked } });
    const port = { bind: () => ({ list: registry.list, execute: asked }) };
    const reply = await handleMcpLine(port, () => ({ name: "keepdeck", version: "0" }), JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }), { pane: "pane-1" }).then(readMcpReply);
    const tools = listOf(recordOf(recordOf(JSON.parse(reply ?? ""), "the reply").result, "its result").tools, "the tools");
    const lines = tools.flatMap((tool) => {
      const { name, description, inputSchema } = recordOf(tool, "a tool");
      const { properties, required } = recordOf(inputSchema, "its arguments");
      const needed = new Set(required === undefined ? [] : listOf(required, "those it needs"));
      const args = Object.entries(recordOf(properties, "the arguments")).map(([arg, schema]) => {
        const { type, description: about } = recordOf(schema, arg);
        return `- ${arg} (${String(type)}${needed.has(arg) ? ", required" : ""}): ${String(about)}`;
      });
      return [`## ${String(name)}`, String(description), ...args, ""];
    });
    await expect(lines.join("\n")).toMatchFileSnapshot("./agentTools.golden.txt");
  });
});
