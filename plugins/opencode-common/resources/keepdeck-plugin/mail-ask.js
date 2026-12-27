// @ts-check
/**
 * Asking the deck for this pane's mail — the half of the courier both
 * opencode generations share. How the answer is put into the session is each
 * generation's own (mail-courier.js on 1.x, mail-courier-v2.js on 2.x).
 */
import { randomUUID } from "node:crypto";
import { makeEnvelope, sendEnvelope } from "./keepdeck-bridge.js";

/** @typedef {{ dir: string, pane: string, token: string, socket: string }} Bridge */
/** `role` belongs to the conversation the ask named, and to no other place.
 * @typedef {{ v: number, role?: string, context?: string, prompt?: string }} MailAnswer */

/** The answer shape the courier understands. The deck stamps it; a shape
 * change bumps it, and an answer from a version this cannot read is dropped
 * rather than half-applied — a pane spawned before an update is still running
 * this exact file. */
export const REPLY_VERSION = 1;

/**
 * Ask the deck what is waiting, and wait for the answer.
 *
 * The envelope is an `agent.status` one because that is the lane the deck
 * answers questions on — one round trip, one handler, so a pane can never be
 * told two things about itself in an order nobody chose. The event it carries
 * is ours, and it reports one thing beside asking: that the conversation was
 * compacted since the deck last heard of it (`compacted`). The deck then
 * answers with what a compaction may have dropped, the brief and the role's
 * core, in this very reply. Said until the deck takes it.
 *
 * The answer comes back on the same call, so there is no file to poll for and
 * no window in which an answer exists that nobody has come for; the deck
 * learns from the send itself whether anyone was there, and puts the
 * messages back when nobody was.
 */
/** @param {Bridge} bridge */
export function mailAsk(bridge) {
  /** When each conversation was compacted, until the deck hears of it.
   * @type {Map<string, number>} */
  const untold = new Map();
  /** @param {string} session @param {number} at */
  const remember = (session, at) => {
    untold.set(session, at);
    // Subagents' are never told, nor those the user does not come back to.
    if (untold.size > 256) untold.delete(untold.keys().next().value ?? "");
  };
  /** @param {string} target @param {string | null} session @param {string} [type] @param {boolean} [roleMissing]
   * @returns {Promise<MailAnswer | null>} */
  const ask = async (target, session, type = "mail.ask", roleMissing = false) => {
    // The deck reads nothing of an ask that is not the main agent's.
    const compacted = session && target === "root" ? untold.get(session) : undefined;
    // Taken before the ask goes out: tool calls end in parallel, and each
    // asks. Put back below if the deck did not hear it.
    if (session && compacted !== undefined) untold.delete(session);
    const envelope = makeEnvelope(bridge, "agent.status", {
      reply: randomUUID(),
      // Where the answer will land, as the courier knows it: the deck hands
      // mail only to the pane's MAIN agent, and only this side can say whether
      // the session it is about to write into is the root. An ask naming no
      // target is refused before anything leaves the queue.
      //
      // `type` is the channel (plugins/opencode-common/src/mail.ts): `mail.ask` at a
      // turn's edges, `mail.ask.tool` after a tool call mid-turn.
      //
      // `session` is the conversation itself, for the role the deck repeats in
      // it. A pane with none yet names none. `roleMissing`: its requests pass
      // no system hook (role-prompt.js), so the role has to go in here, whole.
      // `compacted` is a time: the turn may have failed since.
      event: {
        type, target, ...(session && { session }), ...(roleMissing && { roleMissing }), ...(compacted !== undefined && { compacted }),
      },
    });
    const sent = await sendEnvelope(bridge, envelope);
    if (session && compacted !== undefined && !sent.accepted && !untold.has(session)) remember(session, compacted);
    // Null covers every ending but an answer with content: nothing was waiting,
    // the deck went quiet, nothing was listening. They differ in diagnosis and
    // not in what this turn does — there is nothing to inject either way, and
    // the queue keeps whatever it kept.
    return sent.answer === null ? null : readAnswer(sent.answer);
  };
  return {
    ask,
    /** opencode compacted this conversation.
     * @param {string | undefined} session */
    compacted(session) {
      if (session) remember(session, Date.now());
    },
  };
}

/** One reading of the deck's answer. An EMPTY one is a real answer and the
 * common one: nothing was waiting.
 * @param {string} body
 * @returns {MailAnswer | null}
 */
function readAnswer(body) {
  if (body === "") return null;
  try {
    const parsed = JSON.parse(body);
    if (typeof parsed !== "object" || parsed === null || parsed.v !== REPLY_VERSION) return null;
    /** @type {MailAnswer} */
    const answer = { v: REPLY_VERSION };
    if (typeof parsed.role === "string") answer.role = parsed.role;
    if (typeof parsed.context === "string") answer.context = parsed.context;
    if (typeof parsed.prompt === "string") answer.prompt = parsed.prompt;
    return answer;
  } catch {
    return null;
  }
}

/** What an answer says without starting a turn: the role, then the brief.
 * @param {{ role?: string, context?: string }} answer */
export const standingText = ({ role, context }) => [role, context].filter(Boolean).join("\n\n");

/** A whole answer as one block of text, brief before the messages.
 * @param {{ role?: string, context?: string, prompt?: string }} answer */
export const answerText = (answer) => [standingText(answer), answer.prompt].filter(Boolean).join("\n\n");
