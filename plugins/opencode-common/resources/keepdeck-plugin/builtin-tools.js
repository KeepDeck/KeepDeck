// @ts-check
import { request, toolsOf } from "./deck-tools.js";
import { isRecord } from "./guards.js";

// editor.add belongs to the whole location. Per-terminal metadata may
// travel only in a verified call's answer on its original route.
/** @type {import("./deck-tools.js").DeckTool[]} */
export const BUILTIN_TOOLS = [
  {
    name: "builtin_list",
    description: "List built-in KeepDeck tools and their input schemas for this conversation.",
    inputSchema: { type: "object", properties: {}, additionalProperties: false },
  },
  {
    name: "builtin_call",
    description: "Run an exact tool from builtin_list with its declared arguments.",
    inputSchema: {
      type: "object",
      properties: {
        tool: { type: "string", description: "Exact name from builtin_list" },
        arguments: { type: "object", additionalProperties: true },
      },
      required: ["tool"],
      additionalProperties: false,
    },
  },
];

/** @param {string} name */
export const isBuiltinTool = (name) => BUILTIN_TOOLS.some((tool) => tool.name === name);

/** @param {string} name @param {Record<string,unknown>} args */
export function builtinResource(name, args) {
  if (name === "builtin_list" && !Object.keys(args).length) return "*";
  if (name !== "builtin_call" || typeof args.tool !== "string" || !/^[a-zA-Z0-9_-]+$/.test(args.tool) ||
      Object.keys(args).some((key) => key !== "tool" && key !== "arguments") ||
      (args.arguments !== undefined && (!isRecord(args.arguments) || Array.isArray(args.arguments)))) {
    throw new Error("Expected an exact tool from builtin_list and its arguments");
  }
  return args.tool;
}

/** @param {string} name @param {Record<string,unknown>} args @param {string} conversation
 * @param {{path:string, token:string, signal:AbortSignal, open:Set<import("node:net").Socket>}} client
 * @param {()=>Promise<boolean>} running */
export async function invokeBuiltin(name, args, conversation, client, running) {
  const tool = builtinResource(name, args);
  const tools = toolsOf(await request({ ...client, method: "deck/builtin_list", params: { conversation } }));
  if (!await running()) return;
  if (name === "builtin_list") {
    return { result: { content: [{ type: "text", text: JSON.stringify({ tools }) }] } };
  }
  if (tools.filter((entry) => entry.name === tool).length !== 1) return;
  const reply = await request({ ...client, method: "deck/builtin_call",
    params: { conversation, name: tool, arguments: args.arguments ?? {} } });
  if (await running()) return reply;
}
