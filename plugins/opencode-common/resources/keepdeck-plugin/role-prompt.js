// @ts-check
/**
 * The pane's role, in the system prompt of its main conversations.
 *
 * opencode builds the system prompt anew for every request, so the role is
 * added to each one and stored in no conversation: it is there after `/new`,
 * after a compaction and on every step of a turn. A subagent is given none:
 * the role is the pane's, not its helpers'.
 */
import { ROLE_ENV } from "./deck-socket.js";
import { parentLookupV1 } from "./opencode-v1.js";
import { paneSession } from "./pane-session.js";
import { toldTexts } from "./system-text.js";

/** A request waits this long to learn whose conversation it is of, then goes
 * without the role. A late answer serves the next request. */
const LOOKUP_MS = 1000;

/** @template T @param {Promise<T>} answer @returns {Promise<T | undefined>} */
async function inTime(answer) {
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  let timer;
  /** @type {Promise<undefined>} */
  const late = new Promise((resolve) => {
    timer = setTimeout(() => resolve(undefined), LOOKUP_MS);
  });
  try {
    return await Promise.race([answer, late]);
  } finally {
    clearTimeout(timer);
  }
}

/** This process's role, taken out of the environment: an opencode the agent
 * starts in its shell would inherit it. Kept here, as opencode can start the
 * plugin twice in one process.
 * @type {string | undefined} */
let own;

/**
 * opencode 1.x: the pane is a process of its own, so every main conversation
 * in it is the pane's. The request for a conversation's title goes through
 * this hook too, and opencode does not say which request it is.
 * @param {unknown} [input]
 */
export function startRole(input) {
  own ??= process.env[ROLE_ENV];
  delete process.env[ROLE_ENV];
  const role = own;
  if (!role) return {};
  const client = input && typeof input === "object" && "client" in input ? input.client : undefined;
  const pane = paneSession(parentLookupV1(client));
  return {
    /** @param {{ sessionID?: string }} info @param {{ system?: unknown[] }} output */
    "experimental.chat.system.transform": async (info, output) => {
      if (!info?.sessionID || !Array.isArray(output?.system)) return;
      // Only a confirmed main conversation. "unknown" may be a subagent, and it
      // is remembered nowhere: the next request asks opencode again.
      if ((await inTime(pane.classify(info.sessionID))) !== "root") return;
      output.system.push(role);
    },
  };
}

/**
 * opencode 2.x: one server holds the conversations of several panes, so the
 * role is that of the terminal showing the conversation. A conversation keeps
 * it once nobody shows it, for the turn the user walked away from.
 * @param {(sessionID: string) => string | undefined} shown The role of the
 *   terminals that show the conversation, "" when they have none or disagree;
 *   undefined while no terminal shows it.
 * @param {import("./pane-session.js").Lookup} lookup
 * @returns {import("./system-text.js").SystemText}
 */
export function sharedRole(shown, lookup) {
  const told = toldTexts();
  return async ({ sessionID }) => {
    const role = shown(sessionID);
    const before = told.get(sessionID);
    if (role === undefined) return before ?? "";
    // A user can open a subagent's own screen. One that was told a role is
    // known to be no subagent; any other is asked about, each time.
    if (before === undefined) {
      if (!role) return "";
      const found = await inTime(lookup(sessionID));
      if (!found || found.parentID) return "";
    }
    return told.set(sessionID, role);
  };
}
