// @ts-check
import { isBuiltinTool } from "./builtin-tools.js";
import { isRecord } from "./guards.js";
import { request, rpcResult, toolKey, toolsOf } from "./deck-tools.js";

// A location has one registry. Server names and schemas belong to the
// requesting conversation only, so neither is part of these definitions.
const server = { type: "string", description: "Exact MCP server name from library_list" };
/** @type {import("./deck-tools.js").DeckTool[]} */
export const LIBRARY_TOOLS = [
  {
    name: "library_list",
    description: "List MCP servers, tools and input schemas available to this pane. Optionally select one server.",
    inputSchema: { type: "object", properties: { server }, additionalProperties: false },
  },
  {
    name: "library_call",
    description: "Call a tool listed by library_list using its exact server and tool names and input schema.",
    inputSchema: {
      type: "object",
      properties: {
        server,
        tool: { type: "string", description: "Exact MCP tool name" },
        arguments: { type: "object", additionalProperties: true },
      },
      required: ["server", "tool"],
      additionalProperties: false,
    },
  },
];

/** @param {string} name */
export const isLibraryTool = (name) => LIBRARY_TOOLS.some((tool) => tool.name === name);

/** OpenCode stores "always" as a glob. Escape both the separator and
 * metacharacters so one approval never matches another server or tool.
 * @param {string} name @param {Record<string,unknown>} args */
export function permissionResource(name, args) {
  if (name !== "library_call") return "*";
  if (typeof args.server !== "string" || !args.server || typeof args.tool !== "string" || !args.tool) {
    throw new Error("Expected a library server and tool name");
  }
  const encode = (/** @type {string} */ value) => encodeURIComponent(value).replace(/\*/g, "%2A");
  return encode(args.server) + "/" + encode(args.tool);
}

/** Never allow an ordinary deck command to alias a library permission.
 * @param {unknown} reply */
export function deckCatalog(reply) {
  return toolsOf(reply).filter((tool) => !isLibraryTool(toolKey(tool.name)) && !isBuiltinTool(toolKey(tool.name)));
}

/** Take a private snapshot at TUI startup. Invalid selection grants nothing.
 * @param {string | undefined} raw
 * @returns {Set<string>} */
export function selectedServers(raw) {
  try {
    const names = JSON.parse(raw ?? "[]");
    if (Array.isArray(names) && names.every((name) =>
      typeof name === "string" && name.length > 0 && name !== "keepdeck")) return new Set(names);
  } catch { /* malformed launch environment */ }
  return new Set();
}

/** What `library` says about itself, "" when it says nothing. Opens the server
 * if no one has yet.
 * @param {{path:string, token:string, signal?:AbortSignal, open:Set<import("node:net").Socket>}} client
 * @param {string} library */
export async function instructionsOf(client, library) {
  const result = rpcResult(await request({ ...client, library, method: "initialize", params: {} }));
  return isRecord(result) && typeof result.instructions === "string" ? result.instructions.trim() : "";
}

/** Called only after the TUI has verified the running tool part. The
 * greeting selects a server under this terminal's own authenticated role.
 * @param {Set<string>} selected
 * @param {string} name
 * @param {Record<string,unknown>} args
 * @param {{path:string, token:string, signal:AbortSignal, open:Set<import("node:net").Socket>}} client
 * @param {()=>Promise<boolean>} running */
export async function invokeLibrary(selected, name, args, client, running) {
  const { server, tool } = args;
  const invalid = { error: { code: -32602, message: "Invalid library request. Use library_list for this pane." } };
  if (server !== undefined && (typeof server !== "string" || !selected.has(server))) return invalid;
  const list = async (/** @type {string} */ library) =>
    toolsOf(await request({ ...client, library, method: "tools/list", params: {} }));
  if (name === "library_list") {
    if (Object.keys(args).some((key) => key !== "server")) return invalid;
    const servers = await Promise.all((server === undefined ? [...selected] : [server]).map(async (library) => {
      try {
        const [instructions, tools] = await Promise.all([
          instructionsOf(client, library).catch(() => ""), list(library),
        ]);
        // Before the tools: opencode cuts the middle out of a long result.
        return { server: library, ...(instructions && { instructions }), tools };
      } catch {
        return { server: library, error: "Cannot list tools for this server" };
      }
    }));
    return { result: { content: [{ type: "text", text: JSON.stringify({ servers }) }] } };
  }
  if (name !== "library_call" || server === undefined || typeof tool !== "string" || !tool ||
      Object.keys(args).some((key) => !["server", "tool", "arguments"].includes(key)) ||
      (args.arguments !== undefined && (!isRecord(args.arguments) || Array.isArray(args.arguments)))) return invalid;
  // No cached authority and no retry of a possibly completed action. Even
  // after a failure, the next call reads the server's current catalog.
  const offered = await list(server);
  if (offered.filter((entry) => entry.name === tool).length !== 1) return invalid;
  if (!await running()) return;
  return request({
    ...client, library: server, method: "tools/call", params: { name: tool, arguments: args.arguments ?? {} },
  });
}
