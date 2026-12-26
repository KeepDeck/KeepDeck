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
import { toldTexts } from "./system-text.js";

/** @typedef {{ name: string, instructions?: string }} GuidedServer */
/** `settled` once every server has answered or failed.
 * @typedef {{ servers: GuidedServer[], settled: boolean }} Guide */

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
 * Each conversation's guide. Never waits, as every model request passes here.
 * @param {(sessionID: string) => Guide | null} shown The guide of the terminal
 *   that shows the conversation now; null while none does.
 * @returns {import("./system-text.js").SystemText}
 */
export function libraryGuide(shown) {
  const told = toldTexts();
  return ({ sessionID, tools }) => {
    if (!isRecord(tools) || !(`${NAMESPACE}_library_call` in tools)) return "";
    const guide = shown(sessionID);
    const before = told.get(sessionID);
    // A guide still being read never replaces one already told.
    const text = guide && (guide.settled || before === undefined) ? guideText(guide.servers) : before;
    return text === undefined ? "" : told.set(sessionID, text);
  };
}
