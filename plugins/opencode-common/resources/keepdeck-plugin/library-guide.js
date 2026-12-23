// @ts-check
/**
 * What a conversation's library servers say about themselves, in its system
 * prompt — where opencode 2.x puts the instructions of the servers it connects
 * itself, in the same form (packages/core/src/mcp/instructions.ts at v2.6.4).
 * It cannot do so for these: they are reached through library_call, on the
 * terminal's connections.
 *
 * The text is the servers' own, whole. It goes with each request and is stored
 * nowhere, so it ends with the pane that selected the servers.
 */
import { NAMESPACE } from "./deck-tools.js";
import { isRecord } from "./guards.js";

/** @typedef {{ name: string, instructions?: string }} GuidedServer */
/** `settled` once every server has answered or failed.
 * @typedef {{ servers: GuidedServer[], settled: boolean }} Guide */

/** Conversations remembered at once; the one said longest ago goes first. */
const REMEMBERED = 512;

/** The requests that carry a conversation's tools and system prompt. Each has a
 * hook of its own, and a compaction reuses the prompt cache of the requests
 * before it only while their prompts are the same. */
const REQUESTS = ["context", "compaction", "generate"];

/** @param {Record<string, unknown>} frame @returns {Guide | null} */
export function guideOf(frame) {
  if (!Array.isArray(frame.servers)) return null;
  const servers = frame.servers.flatMap((server) =>
    isRecord(server) && typeof server.name === "string" && server.name
      ? [{ name: server.name, ...(typeof server.instructions === "string" && { instructions: server.instructions }) }]
      : []);
  return { servers, settled: frame.settled === true };
}

/** @param {GuidedServer[]} servers */
export function guideText(servers) {
  if (servers.length === 0) return "";
  return [
    "<mcp_instructions>",
    ...servers.flatMap(({ name, instructions }) => [
      `  <server name="${name}">`,
      `    Use tools from this server through \`${NAMESPACE}_library_call\`.`,
      ...(instructions ? instructions.split("\n").map((line) => `    ${line}`) : []),
      "  </server>",
    ]),
    "</mcp_instructions>",
  ].join("\n");
}

/**
 * Add each conversation's guide to its requests.
 * @param {{ hook: (name: string, handler: (event: import("./opencode-v2.js").EventData) => Promise<void>) => Promise<unknown> }} session
 * @param {(sessionID: string) => Guide | null} shown The guide of the terminal
 *   that shows the conversation now; null while none does.
 */
export async function installLibraryGuide(session, shown) {
  /** What each conversation was last told. It stays while the user looks at
   * another one mid-turn or the terminal reconnects: a prompt that changes and
   * changes back costs the whole prompt cache twice.
   * @type {Map<string, string>} */
  const told = new Map();
  /** @param {string} id */
  const textFor = (id) => {
    const guide = shown(id);
    const before = told.get(id);
    // A guide still being read never replaces one already told.
    const text = guide && (guide.settled || before === undefined) ? guideText(guide.servers) : before;
    if (text === undefined) return "";
    told.delete(id);
    told.set(id, text);
    if (told.size > REMEMBERED) told.delete(told.keys().next().value ?? "");
    return text;
  };
  for (const request of REQUESTS) {
    // Never waits, as every model request passes here, and has nothing to
    // throw: opencode fails the turn over a hook that does.
    await session.hook(request, async (event) => {
      if (!event?.sessionID || !Array.isArray(event.system)) return;
      if (!isRecord(event.tools) || !(`${NAMESPACE}_library_call` in event.tools)) return;
      const text = textFor(event.sessionID);
      if (text) event.system = [...event.system, { type: "text", text }];
    });
  }
}
