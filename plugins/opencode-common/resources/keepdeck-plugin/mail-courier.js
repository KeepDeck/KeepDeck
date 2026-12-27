// @ts-check
/**
 * KeepDeck mail courier — one of the two components of KeepDeck's opencode
 * plugin (index.js beside this file loads both).
 *
 * It is a SEPARATE component on purpose: the reporter's job is to tell
 * KeepDeck about this pane — identity, usage, turn lifecycle — and it asks
 * for nothing. This one's job is the opposite direction, and only this one
 * ever asks.
 *
 * What it exists for: on every other CLI, a teammate's message reaches an
 * agent by being TYPED into its terminal, where it arrives indistinguishable
 * from what the user typed, or by riding a hook's stdout at a turn boundary.
 * opencode needs neither. A plugin here holds the agent's own server client,
 * so a message can be put into the session directly — with a turn when
 * somebody said something, without one when it is only context the pane must
 * hold from now on.
 *
 * The five moments it asks, and why:
 *
 *   session.created     a conversation just started, so the standing brief
 *                       can land before the first word is spoken
 *   chat.message        the user is sending something anyway — anything
 *                       waiting rides along, and nobody pays for a turn
 *   tool.execute.after  a tool call just returned mid-turn: anything waiting
 *                       rides back to the model with its result, which is how
 *                       a working pane is reached at all — the deck holds
 *                       mail for a working pane rather than wake it
 *   session.idle        a turn just ended
 *   <pane>.wake         the deck rang: mail is waiting for an idle pane and
 *                       nothing else was going to happen (see bridge/nudge.rs)
 *
 * Best-effort throughout, like the reporter beside it: a KeepDeck-less
 * environment, a deck that quit, a full disk — none of it may break the
 * user's session, so every failure here ends in silence.
 */
import { randomBytes } from "node:crypto";
import { parentLookupV1 } from "./opencode-v1.js";
import { paneSession } from "./pane-session.js";
import { readBridge } from "./keepdeck-bridge.js";
import { createCourierPolicy } from "./courier-policy.js";
import { watchDoorbell } from "./doorbell.js";
import { follower } from "./follower.js";
import { answerText, mailAsk, standingText } from "./mail-ask.js";
import { channelV1 } from "./role-prompt.js";
import { promptSelection } from "./prompt-selection.js";

/** @typedef {{ id?: string, type?: string, text?: string, synthetic?: boolean, sessionID?: string, messageID?: string }} Part */
/** @typedef {{ type: string, properties?: { sessionID?: string, info?: { id?: string, parentID?: string }, status?: string | { type?: string } } }} CourierEvent */
/** @typedef {import("./mail-ask.js").MailAnswer} MailAnswer */
/** @typedef {{ session: { promptAsync: (query: { path: { id: string }, body: Record<string, unknown> }) => Promise<{ error?: unknown }>, create: (query: { body: Record<string, unknown> }) => Promise<{ error?: unknown, data?: { id?: string } }>, get?: (query: { path: { id: string } }) => Promise<{ error?: unknown, data?: { id?: string, parentID?: string } & import("./prompt-selection.js").SessionInfo }> }, tui?: { appendPrompt?: (query: { body: { text: string } }) => Promise<{ error?: unknown }>, submitPrompt?: () => Promise<{ error?: unknown }>, publish: (query: { body: { type: string, properties: { sessionID: string } } }) => Promise<unknown> } }} CourierClient */

/** @param {unknown} [input] */
export async function startCourier(input = {}) {
  const bridge = readBridge();
  if (!bridge) return {}; // not spawned by KeepDeck — stay inert
  const { dir } = bridge;
  const candidate = input && typeof input === "object" && "client" in input ? input.client : undefined;
  const client = candidate && typeof candidate === "object" ? /** @type {CourierClient} */ (candidate) : undefined;
  // Without the client there is no way to put anything into the session, and
  // asking would take messages out of the deck's queue to drop them.
  if (!client?.session?.promptAsync) return {};

  /**
   * The pane's conversation, and whether its turn is running — ONE object,
   * shared with the reporter beside this file.
   *
   * Both of those used to be kept here as well, derived from the same events
   * by a different path, and the two answers had already drifted apart: this
   * side cleared what it knew of a conversation's ancestry where the reporter
   * preserved it. Two answers to "is this the pane's conversation" means mail
   * delivered into a session whose turns the deck is not watching — which the
   * comment below `adoptRoot` records as having happened.
   *
   * opencode mints the root lazily: a pane nobody has spoken to yet has none,
   * which is why `viaTui` below exists at all.
   */
  const pane = paneSession(parentLookupV1(client));

  /** Ask the deck what is waiting (mail-ask.js). */
  const deckMail = mailAsk(bridge);
  /** @param {string} target @param {string | null} sessionID @param {string} [type] */
  const ask = (target, sessionID, type) => deckMail.ask(target, sessionID, type, channelV1.missing(sessionID));

  /** @param {string} text @param {boolean} synthetic */
  const textPart = (text, synthetic) => ({
    type: "text",
    text,
    ...(synthetic ? { synthetic: true } : {}),
  });

  /**
   * A part for a message opencode is already building, as opencode builds
   * its own: `chat.message` runs after the server has given every part its
   * `id`, `sessionID` and `messageID`, and saving one without them fails the
   * whole prompt (1.16.0 on — a durable event needs the session). Its id
   * sorts after every part already in `parts`, because opencode reads a
   * message's parts back ordered by id.
   */
  /** @param {string} text @param {boolean} synthetic @param {{ id: string, sessionID: string }} message @param {Part[]} parts */
  const messagePart = (text, synthetic, message, parts) => ({
    id: partIDAfter(parts),
    sessionID: message.sessionID,
    messageID: message.id,
    ...textPart(text, synthetic),
  });


  /**
   * Whether a client call actually worked.
   *
   * The generated client does NOT throw on a failed request — it RESOLVES
   * with `{error}` — so an await inside a try/catch reports success for a
   * rejected call. That is not a hypothetical: every delivery this courier
   * made in its first version was silently dropped that way, because the
   * arguments were built in the wrong shape and nothing ever said so.
   */
  /** @param {{ error?: unknown } | undefined} result */
  const ok = (result) => !result?.error;

  /**
   * Put an answer into the pane's live session.
   *
   * The two halves land differently because they ARE different:
   *
   * - `context` is the standing brief. `noReply` stores it without running
   *   the model (opencode's own word for this — it injects project moves the
   *   same way), and `synthetic` keeps a wall of setup text out of the
   *   transcript the user is reading. Nothing was said to anybody, so nothing
   *   should start.
   * - `prompt` is somebody's words, and they are worth a turn: a message
   *   that sits unread until the user next happens to type is not delivered
   *   in any sense that matters. It is NOT synthetic — the person watching
   *   this pane should see what arrived and why their agent just moved.
   */
  /** @param {MailAnswer} answer @param {string} sessionID @param {Record<string, unknown>} [chosen] */
  const viaSession = async (answer, sessionID, chosen) => {
    // Both calls run as the session's own selection says (prompt-selection.js).
    // A session the courier just made holds none of the user's yet: its
    // selection comes from the one they left, `chosen`.
    const selection = chosen ?? (await promptSelection(client, sessionID));
    let delivered = true;
    const standing = standingText(answer);
    if (standing) {
      delivered =
        ok(
          await client.session.promptAsync({
            path: { id: sessionID },
            body: { ...selection, noReply: true, parts: [textPart(standing, true)] },
          }),
        ) && delivered;
    }
    if (typeof answer.prompt === "string" && answer.prompt) {
      delivered =
        ok(
          await client.session.promptAsync({
            path: { id: sessionID },
            body: { ...selection, parts: [textPart(answer.prompt, false)] },
          }),
        ) && delivered;
    }
    return delivered;
  };

  /**
   * The one path for a pane that has no session yet.
   *
   * opencode mints a session at the first message, so a pane nobody has
   * spoken to has nothing to inject into — and a session created here would
   * not be the one the TUI is showing. Submitting through opencode's own
   * prompt is what a keystroke would do, minus the keystroke: no PTY, no
   * bracketed paste, no text left sitting in a composer because the submit
   * went missing.
   *
   * Both halves go together — it is all landing in the same first turn of
   * the same fresh conversation, and dropping the brief to keep this tidy
   * would lose it for good: the deck has already handed it over.
   */
  /** @param {MailAnswer} answer */
  const viaTui = async (answer) => {
    if (!client?.tui?.appendPrompt || !client?.tui?.submitPrompt) return false;
    const text = answerText(answer);
    if (!text) return false;
    if (!ok(await client.tui.appendPrompt({ body: { text } }))) return false;
    return ok(await client.tui.submitPrompt());
  };

  /**
   * Ask, then deliver whatever came back — into the session the pane is.
   *
   * A session delivery that did not work falls through to the TUI rather than
   * ending here. The deck books a message the moment it hands it over, so
   * anything dropped at this point is dropped for good — a visible delivery
   * the user can see is worth more than a tidy failure nobody hears about.
   */
  const deliver = async () => {
    // The target is fixed BEFORE the ask: the pane may rebind while the
    // answer is in flight, and what the deck was told is where it lands. An
    // unbound pane is reached through the TUI's own prompt, which is the main
    // agent's by construction. A bound one is the root this pane adopted —
    // and an adoption made while the client could not classify it is
    // "unknown", which the deck answers with nothing until it can.
    const root = pane.bound ? pane.root : null;
    const target = root ? await pane.classify(root) : "root";
    const answer = await ask(target, root ?? null);
    if (!answer) return;
    try {
      if (root && (await viaSession(answer, root))) return;
      // The input box is whatever conversation is on screen now, and it
      // starts a turn: no place for the role of the one that refused it.
      await viaTui({ ...answer, role: undefined });
    } catch {
      // Best-effort to the end: the user's session must survive anything
      // this file gets wrong.
    }
  };

  /**
   * Where mail may go — the conversation on screen, or a session made for it
   * on the home screen — is shared with 2.x (courier-policy.js). What is 1.x
   * here is how: the client's calls, and the TUI's own select event.
   */
  const policy = createCourierPolicy({
    pane,
    screen: () => follower().screen(),
    ask: (target, sessionID) => ask(target, sessionID).then((answer) => answer ?? undefined),
    deliverToPane: deliver,
    adapter: {
      selectionOf: (sessionID) => promptSelection(client, sessionID),
      createSession: async () => {
        const made = await client.session.create({ body: {} });
        return ok(made) && made?.data?.id ? made.data.id : null;
      },
      show: async (sessionID) =>
        client.tui?.publish({ body: { type: "tui.session.select", properties: { sessionID } } }),
      deliver: viaSession,
    },
  });
  /** One at a time. Two collections in flight would race for the same queue
   * and could inject a brief after the message that assumed it. */
  /** @type {Promise<unknown>} */
  let work = Promise.resolve();
  /** @param {() => Promise<unknown>} job */
  const enqueue = (job) => {
    work = work.then(job).catch(() => {});
    return work;
  };

  /**
   * Take `sessionID` as this pane's conversation, if it is one.
   *
   * `session.created` is not enough on its own. A RESUMED pane (`-s <id>`,
   * which is how every pane comes back after a restart) never fires a root
   * one — the session reporter beside this file learned that the hard way and
   * binds on the first completed message instead. Without this, the pane
   * stayed unbound for its whole life: `session.idle` returned early, so
   * nothing was ever collected at a turn boundary, and every doorbell fell
   * through to the TUI submit.
   *
   * The parent check is what keeps it honest — the task tool creates child
   * sessions in this same process, and a child's events can be the first this
   * courier sees; adopting one would bind the pane to a leaf that ends. That
   * check lives in the shared pane session, so the two components cannot answer
   * it differently — and now cannot hold different answers either.
   */
  /** @param {string | undefined} sessionID */
  const adoptRoot = async (sessionID) => {
    if (!sessionID || pane.bound) return;
    // A child's own session is not the pane's, but its ROOT is — and the ask
    // that classified it already paid for that answer. Walking up rather than
    // giving up is what makes this agree with the reporter beside it, which
    // binds the pane to the same root from the same evidence. Declining left
    // the courier bound to nothing on exactly the case it exists for: a pane
    // resumed mid-task, where a subagent's events come first.
    //
    // `unknown` — the client could not say — adopts, for the reason the
    // shared session gives: a pane bound to nothing is unreachable, and the
    // doorbell is the only other way in.
    const kind = await pane.classify(sessionID);
    // The binding itself refuses a second answer, and the reason survives the
    // move: this ran its guard before an await, `chat.message` calls it
    // outside the delivery queue's serialization, and so two events can both
    // find the pane unbound. The SLOWER one — an unrelated subagent, whose
    // chain takes an extra hop — landed last and won, rebinding the pane to
    // somebody else's conversation for the life of the process.
    pane.bindFromChain(
      kind === "child" ? pane.rootOf(sessionID) : sessionID,
      pane.chain(sessionID),
    );
  };

  /** @param {CourierEvent} event */
  const onEvent = async (event) => {
    const props = event?.properties ?? {};
    switch (event?.type) {
      case "session.created": {
        const created = props.info;
        if (!created?.id) return;
        // Root sessions only: the task/subagent tool creates children in this
        // same process, and binding to one would follow a transient leaf.
        if (created.parentID) {
          pane.note(created.id, created.parentID);
          return;
        }
        // A new root is a new generation — nothing from the old conversation
        // rolls up to it, and its child ids answer about a session that ended.
        // Refused when it is already the current one: the reporter beside this
        // file sees the same event and says the same thing.
        pane.newGeneration(created.id);
        // One `viaHome` made is its own to deliver into, once it is shown —
        // and it may never be.
        if (policy.ours(created.id)) return;
        // A conversation just began — the standing brief belongs in it before
        // the first word, not after whatever the user says next. Delivered
        // to it whatever the screen file says yet: it lags the TUI by a poll,
        // and a root session appearing is the TUI's own — on screen.
        await deliver();
        return;
      }
      case "session.status": {
        const status =
          typeof props.status === "object" ? props.status?.type : props.status;
        if (status !== "busy") return;
        // Adopted for its ROOT alone. Whether a turn is running stopped
        // mattering here when the doorbell started being answered mid-turn:
        // the flag this used to keep had exactly one reader, and it was the
        // refusal that made steering this agent impossible.
        await adoptRoot(props.sessionID);
        return;
      }
      case "session.idle": {
        await adoptRoot(props.sessionID);
        if (props.sessionID !== pane.root) return;
        // Still the cheapest turn a message will ever get, and still where
        // anything that arrived without a ring lands.
        await policy.collect();
        return;
      }
      default:
    }
  };

  /**
   * The deck's doorbell (doorbell.js).
   *
   * The deck rings an IDLE pane. A working one it holds for a boundary, and
   * mid-turn that boundary is `tool.execute.after` below. This used to be
   * written as the pane's mid-turn channel, but the deck stopped ringing a
   * working pane (7e927dfe) and nothing took its place until that hook. A
   * ring is still answered whenever it comes: answering one is never wrong.
   *
   * The words travel through the courier's own ask, framed and attributed.
   * Nothing is typed into the terminal here.
   */
  // Through the queue: `collect` is not re-entrant, and a ring landing while
  // one is in flight has to follow it rather than race it.
  watchDoorbell(dir, () => enqueue(() => policy.collect({ rung: true })));

  // The pane moved to the session the user opened, and the deck knows
  // (follower.js): whatever waits belongs there now.
  follower().onSettled(() => enqueue(() => policy.collect()));

  return {
    // opencode does not await plugin event promises, so the queue is what
    // keeps two collections from overlapping.
    /** @param {{ event: CourierEvent }} input */
    event: ({ event }) => {
      // Told at once, not in turn: a conversation the user started while
      // `viaHome` is under way must stop it before it shows its own.
      const info = event?.type === "session.created" ? event.properties?.info : undefined;
      if (info?.id && !info.parentID) policy.rootAppeared(info.id);
      // At once too: the tool call that ends next asks past this queue.
      if (event?.type === "session.compacted") deckMail.compacted(event.properties?.sessionID);
      return enqueue(() => onEvent(event));
    },
    /**
     * The user is sending something, so anything waiting rides along inside
     * the same request. This is the only delivery that costs nothing at all —
     * no extra turn, no wake — and it is why the hook is awaited: the parts
     * have to be there before the request is built.
     */
    /** @param {Record<string, unknown> & { sessionID?: string }} info @param {{ message?: { id?: string, sessionID?: string }, parts?: Part[] }} output */
    "chat.message": async (info, output) => {
      const sessionID = info?.sessionID;
      if (!sessionID) return;
      // First contact with a lazily-minted session: this fires for the very
      // message that creates it.
      await adoptRoot(sessionID);
      if (sessionID !== pane.root) return;
      // Behind whatever is already collecting. This hook is not IN the queue
      // — it has to await its own answer to put the parts in place before the
      // request is built — so without this a session.created still in flight
      // could hand its brief over after this message took the task that
      // assumed it. Waiting costs at most what an ask costs, which is what
      // this hook was going to spend anyway.
      await work;
      const message = output?.message;
      if (!message?.id || !message?.sessionID || !Array.isArray(output?.parts)) return;
      const messageRef = { id: message.id, sessionID: message.sessionID };
      // Only once the parts can be placed is anything taken: the deck books a
      // message as delivered the moment it hands it over. The target is the
      // root's classification, as `collect` gives it — a root the client
      // could not classify names nobody, and the deck holds.
      const answer = await ask(await pane.classify(sessionID), sessionID);
      if (!answer) return;
      const standing = standingText(answer);
      if (standing) output.parts.push(messagePart(standing, true, messageRef, output.parts));
      if (typeof answer.prompt === "string" && answer.prompt) {
        output.parts.push(messagePart(answer.prompt, false, messageRef, output.parts));
      }
    },
    /**
     * A tool call just returned while the turn runs, so anything waiting
     * rides back to the model with its result — the same moment claude's
     * `PostToolBatch` and codex's `PostToolUse` give the deck. opencode
     * hands the result to the model after this hook, in this same turn
     * (packages/opencode/src/session/tools.ts), and every tool passes
     * through it, MCP tools included.
     *
     * The pane's main agent only: a subagent's tool calls run in its own
     * session, and mail landing there would be read by nobody the sender
     * meant.
     */
    /** @param {Record<string, unknown> & { sessionID?: string }} info @param {{ output?: string }} output */
    "tool.execute.after": async (info, output) => {
      if (!info?.sessionID || info.sessionID !== pane.root) return;
      // A turn running where the user is not looking is not reached.
      if (!policy.visible()) return;
      if (typeof output?.output !== "string") return;
      // Behind whatever is already collecting, as `chat.message` is.
      await work;
      const answer = await ask(await pane.classify(info.sessionID), info.sessionID, "mail.ask.tool");
      const text = answer ? answerText(answer) : "";
      if (text) output.output = `${output.output}\n\n${text}`;
    },
  };
}

/**
 * An opencode part id that sorts after every id in `parts`: `prt_`, 12 hex
 * digits of time-and-counter, then 14 random base62 characters — the shape
 * of opencode's own ascending ids (packages/opencode/src/id/id.ts).
 *
 * Above the highest one already there, not merely "now": opencode mints the
 * message's own parts in the same millisecond this runs, with a counter this
 * process cannot see, so a fresh time-and-counter of our own could land
 * below theirs — and opencode reads parts back ordered by id. The hex head
 * alone then decides the order, whatever the random tail.
 */
const BASE62 = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const PART_HEAD = /^prt_([0-9a-f]{12})/;
const PART_HEAD_BITS = 0xffffffffffffn;
/** @param {Part[]} parts @param {number} [now] */
function partIDAfter(parts, now = Date.now()) {
  const floor = parts.reduce((highest, part) => {
    const head = PART_HEAD.exec(typeof part?.id === "string" ? part.id : "");
    const value = head ? BigInt(`0x${head[1]}`) : 0n;
    return value > highest ? value : highest;
  }, 0n);
  // opencode keeps the low 48 bits of time × 4096 + counter; compare there.
  const fresh = (BigInt(now) * 0x1000n) & PART_HEAD_BITS;
  const head = (((floor >= fresh ? floor : fresh) + 1n) & PART_HEAD_BITS).toString(16).padStart(12, "0");
  const random = Array.from(randomBytes(14), (byte) => BASE62[byte % 62]).join("");
  return `prt_${head}${random}`;
}
