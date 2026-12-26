// @ts-check
/**
 * Asking the deck for this pane's mail — the half of the courier both
 * opencode generations share. How the answer is put into the session is each
 * generation's own (mail-courier.js on 1.x, mail-courier-v2.js on 2.x).
 */
import { randomUUID } from "node:crypto";
import { makeEnvelope, sendEnvelope } from "./keepdeck-bridge.js";

/** @typedef {{ dir: string, pane: string, token: string, socket: string }} Bridge */
/** @typedef {{ v: number, context?: string, prompt?: string }} MailAnswer */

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
  /** Compactions the deck has not heard of, per conversation: a token each,
   * so one that ends while an ask is out is not taken for the one it told.
   * @type {Map<string, symbol>} */
  const untold = new Map();
  /** @param {string} target @param {string | null} session @param {string} [type] @param {boolean} [roleMissing]
   * @returns {Promise<MailAnswer | null>} */
  const ask = async (target, session, type = "mail.ask", roleMissing = false) => {
    // The deck reads nothing of an ask that is not the main agent's.
    const compaction = session && target === "root" ? untold.get(session) : undefined;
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
      event: {
        type, target, ...(session && { session }), ...(roleMissing && { roleMissing }), ...(compaction && { compacted: true }),
      },
    });
    const sent = await sendEnvelope(bridge, envelope);
    if (session && compaction && sent.accepted && untold.get(session) === compaction) untold.delete(session);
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
      if (session) untold.set(session, Symbol(session));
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
    if (typeof parsed.context === "string") answer.context = parsed.context;
    if (typeof parsed.prompt === "string") answer.prompt = parsed.prompt;
    return answer;
  } catch {
    return null;
  }
}

/** The two halves of an answer as one block of text, brief first.
 * @param {{ context?: string, prompt?: string }} answer
 * @returns {string}
 */
export const answerText = (answer) => {
  /** @type {string[]} */
  const halves = [];
  if (typeof answer.context === "string" && answer.context) halves.push(answer.context);
  if (typeof answer.prompt === "string" && answer.prompt) halves.push(answer.prompt);
  return halves.join("\n\n");
};
