// @ts-check
/**
 * KeepDeck mail courier on opencode 2.x — the 2.x twin of mail-courier.js,
 * started by opencode-v2.js. It asks the deck (mail-ask.js) at the same
 * moments, and puts what it gets into the session through 2.x's own domains:
 *
 *   session.created           the brief, before the first word
 *   session.hook("prompt")    the user is sending anyway: ride along in it
 *   tool.hook("execute.after") a tool call returned mid-turn: ride back to
 *                             the model with its result
 *   session.execution.*       a turn ended
 *   the doorbell              mail waits for an idle pane (doorbell.js)
 *   /new, /clear              no mail needed: the next conversation opens on
 *                             the pair of the one left (new-session.js)
 *
 * The brief is standing context and starts no turn (`session.synthetic`,
 * `resume: false`); somebody's words are worth one (`session.prompt`).
 *
 * WHERE mail may go is shared with 1.x (courier-policy.js): only into the
 * conversation the TUI shows, and on the home screen, into a
 * session made for it and shown first — through the TUI half, which alone
 * can navigate on 2.x (show-request.js, tui.js).
 */
import { createCourierPolicy } from "./courier-policy.js";
import { watchDoorbell } from "./doorbell.js";
import { POLL_MS, nativeScreenDir } from "./foreground.js";
import { follower } from "./follower.js";
import { answerText, mailAsk, standingText } from "./mail-ask.js";
import { requestShow } from "./show-request.js";

/** @typedef {{ dir: string, pane: string, token: string, socket: string }} Bridge */
/** @typedef {{ root: string | undefined, left: string | undefined, bound: boolean, classify: (id: string) => Promise<"root" | "child" | "unknown">, rootOf: (id: string) => string, chain: (id: string) => Array<[string, string]>, note: (child: string, parent: string) => void, newGeneration: (id: string) => boolean, bindFromChain: (id: string, keep?: Array<[string, string]>) => boolean, concernsPane: (id: string) => boolean, detach: () => boolean }} Pane */
/** @typedef {{ agent?: unknown, model?: unknown }} Selection */
/** @typedef {{ content?: unknown, output?: unknown }} ToolResult */
/** @typedef {{ sessionID?: string, parentID?: string, model?: { id?: string, providerID?: string }, tokens?: { input?: number, output?: number, reasoning?: number, cache?: { read?: number, write?: number } }, cost?: number, prompt?: { text?: string }, metadata?: Record<string, unknown>, status?: string, result?: ToolResult }} EventData */
/** @typedef {{ type?: string, data?: EventData }} BusEvent */
/** @typedef {{ model: { list: () => Promise<{ data?: Array<{ providerID: string, id: string, limit?: { context?: number } }> }> }, session: { get: (query: { sessionID: string }) => Promise<{ agent?: unknown, model?: unknown, location?: { directory?: string, workspaceID?: string } } | undefined>, create: (query: Record<string, unknown>) => Promise<{ id?: string } | undefined>, synthetic: (input: { sessionID: string, text: string, resume: boolean }) => Promise<unknown>, prompt: (input: { sessionID: string, text: string, metadata: Record<string, unknown> }) => Promise<unknown>, hook: (name: string, handler: (event: EventData) => Promise<void>) => Promise<unknown> }, tool: { hook: (name: string, handler: (event: EventData) => Promise<void>) => Promise<unknown> } }} Context */

/** Older than this, a `/new` is not acted on: the user came back to the
 * conversation before the pane had left it, was typing meanwhile, or has had
 * the home screen to themselves while an earlier delivery ran. */
const BEGAN_FRESH_MS = 3_000;

/** What marks a prompt this courier sent, for the prompt hook to pass by. */
const MAIL_METADATA = { keepdeck: "mail" };

const TURN_ENDS = new Set([
  "session.execution.succeeded",
  "session.execution.failed",
  "session.execution.interrupted",
]);

/** @param {{ context: Context, bridge: Bridge, pane: Pane, resumed?: string, directory?: string }} input */
export async function startCourierV2({ context, bridge, pane, resumed, directory }) {
  const { ask, compacted } = mailAsk(bridge);
  /** Whether this process is the pane's own server. A terminal of a shared
   * server has only its client, and no hooks. */
  const ownServer = typeof context.session.hook === "function" && typeof context.tool?.hook === "function";
  /** An ask of the courier's own, not one a request brought (`boundary`).
   * A shared terminal cannot see whether another one shows the conversation
   * with another role. Only the server can (`owner`, shared-server.js), so
   * here the ask names no conversation: it brings mail, and never a role.
   * @param {string} target @param {string} sessionID */
  const askAlone = (target, sessionID) => ask(target, ownServer ? sessionID : null);

  /** Put an answer into the pane's conversation. Our own prompt is marked,
   * so the prompt hook below — which opencode runs for it too — passes it by. */
  /** @param {import("./mail-ask.js").MailAnswer | null} answer @param {string} sessionID */
  const deliver = async (answer, sessionID) => {
    if (!answer) return;
    const standing = standingText(answer);
    if (standing) await context.session.synthetic({ sessionID, text: standing, resume: false });
    if (typeof answer.prompt === "string" && answer.prompt) {
      await context.session.prompt({ sessionID, text: answer.prompt, metadata: MAIL_METADATA });
    }
  };

  /**
   * The asks, one at a time and in order: a brief must be taken before the
   * message that assumes it. ONLY the asks — delivery runs outside this
   * chain, because `session.prompt` runs this courier's own prompt hook,
   * which waits on the chain: a delivery inside it waited on itself, and
   * every later prompt on the pane hung behind it (2.1.2, task-375).
   */
  /** @type {Promise<unknown>} */
  let asks = Promise.resolve();
  /**
   * @template T
   * @param {() => Promise<T>} job
   * @returns {Promise<T>}
   */
  const inTurn = (job) => {
    const turn = asks.then(job);
    asks = turn.catch(() => {});
    return turn;
  };

  /** Deliveries, in the order their asks were answered — a chain of its own
   * that no hook waits on. */
  /** @type {Promise<unknown>} */
  let deliveries = Promise.resolve();

  /** Ask, then deliver — into the conversation the pane has, or the one
   * that has just begun (`into`).
   * @param {string} [into]
   */
  const collect = async (into) => {
    const root = into ?? (pane.bound ? pane.root : null);
    if (!root) return;
    // Fixed BEFORE the ask: what the deck was told is where it lands. A
    // conversation that has just begun has no parent by its own creation.
    const answer = await inTurn(async () => {
      const target = into ? "root" : await pane.classify(root);
      // The session the pane was resumed into is bound before opencode was
      // ever asked about it (opencode-v2.js). If opencode cannot find it —
      // deleted since it was recorded — the mail would be taken and written
      // nowhere. Held instead: `-s` names it, and the user's first prompt
      // creates it.
      if (target === "unknown" && root === resumed) return null;
      return askAlone(target, root);
    }).catch(() => null);
    if (!answer) return;
    // Best-effort: the user's session must survive anything this gets wrong.
    deliveries = deliveries.then(() => deliver(answer, root)).catch(() => {});
    await deliveries;
  };

  /** Where mail may go (courier-policy.js); what is 2.x here is how. */
  const policy = createCourierPolicy({
    pane,
    screen: () => follower().screen(),
    // In turn with the prompt hook's asks, as every ask here is.
    ask: (target, sessionID) => inTurn(() => askAlone(target, sessionID)),
    deliverToPane: () => collect(),
    adapter: {
      initialSelection: /** @type {Selection} */ ({}),
      selectionOf: async (sessionID) => {
        const found = await context.session.get({ sessionID });
        return { agent: found?.agent, model: found?.model };
      },
      createSession: async (selection) => {
        // Without a location, opencode 2.6.4 files the session under the
        // server's own directory. On a shared server that is a private one with
        // no terminal: no KeepDeck tools, no staged skills.
        const made = await context.session.create({
          ...(directory ? { location: { directory } } : {}),
          ...(selection?.agent ? { agent: selection.agent } : {}),
          ...(selection?.model ? { model: selection.model } : {}),
        });
        return made?.id ?? null;
      },
      show: async (sessionID) => requestShow(nativeScreenDir() ?? bridge.dir, sessionID),
      // Our own prompt is marked, so it does not wait on the asks chain.
      deliver: (answer, sessionID) => deliver(answer, sessionID),
    },
  });

  /** One collection at a time: the policy's home-screen delivery is not
   * re-entrant, and a ring landing mid-collection follows it. */
  /** @type {Promise<unknown>} */
  let work = Promise.resolve();
  /** @param {() => Promise<unknown>} job */
  const enqueue = (job) => {
    work = work.then(job).catch(() => {});
    return work;
  };

  /** The conversation the user's last `/new` leaves (new-session.js), until
   * the pane has left it too. */
  /** @type {(import("./new-session.js").Left & { at: number }) | undefined} */
  let leaving;
  /** Take it, once, and only for the conversation the pane just left. */
  const takeLeft = () => {
    if (!leaving) return;
    const left = leaving;
    const root = pane.rootOf(left.sessionID);
    const fresh = Date.now() - left.at <= BEGAN_FRESH_MS;
    if (fresh && pane.root === root) return; // Still on it: the move is under way.
    leaving = undefined;
    return fresh && !pane.bound && pane.left === root ? left : undefined;
  };
  /** Whether the conversation left lies where `createSession` makes one, as
   * opencode spells both. From one in another folder, `/new` can lead to that
   * folder (`session.new_location`), and a session made here would take the
   * user out of it. One that cannot be read counts as elsewhere.
   * @param {string} sessionID */
  const isHere = async (sessionID) => {
    const found = await context.session.get({ sessionID }).catch(() => undefined);
    const location = found?.location;
    return !!directory && location?.directory === directory && location.workspaceID === undefined;
  };
  /** Collect where the user is now, or for a ring — after a `/new`, on the
   * pair it left. Without a ring a session is made only when opencode lost
   * that pair. All of it is judged when the job's turn comes: the user may
   * have gone on while it waited.
   * @param {boolean} rung */
  const collectHere = (rung) => enqueue(async () => {
    const left = takeLeft();
    const lost = left && (rung || !left.kept()) && await isHere(left.sessionID);
    return policy.collect({ rung, began: lost ? { model: left.model } : undefined });
  });

  // READY may precede the first screen. Remember a ring until the TUI
  // confirms home, then allow one route change (two polls) for a user
  // starting their own conversation at the same time.
  /** @type {"idle" | "pending" | "opening"} */
  let firstRing = "idle";
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  let opening;
  const cancelOpening = () => {
    firstRing = "idle";
    clearTimeout(opening);
    opening = undefined;
  };
  const openOnRing = () => {
    if (firstRing !== "pending" || opening || follower().screen().kind !== "home") return;
    opening = setTimeout(() => {
      opening = undefined;
      if (follower().screen().kind !== "home") return;
      if (pane.bound || pane.left) return cancelOpening();
      firstRing = "opening";
      void enqueue(async () => {
        try {
          await policy.collect({ rung: true });
        } finally {
          firstRing = "idle";
        }
      });
    }, 2 * POLL_MS);
  };
  follower().onInitialHome(openOnRing);

  // The courier READS the pane's conversation and never moves it: the
  // reporter does, in the order of its own events. Moving it here, ahead of
  // the reporter's queue, made the reporter read its previous events against
  // the new conversation and drop the old one's ending, leaving the pane
  // "working" (review of task-375). A conversation that has just begun gets
  // its brief by its own id — it is the user's, and on screen — unless the
  // policy made it for mail, which is delivered once it is shown.
  /** @param {BusEvent} event */
  const onEvent = (event) => {
    const type = event?.type;
    const data = event?.data ?? {};
    if (type === "session.compaction.ended") return compacted(data.sessionID);
    if (type === "session.created" && data.sessionID && !data.parentID) {
      // Told at once, not in turn: one the user started while a session for
      // mail is being made must stop that before it shows its own.
      const id = data.sessionID;
      policy.rootAppeared(id);
      // During the first ring, the user's prompt hook or the confirmed
      // home delivery takes the mail. Neither needs a separate turn here.
      if (firstRing === "opening") return;
      if (firstRing === "pending") return cancelOpening();
      // After /new the session can announce itself before create returns.
      void enqueue(async () => {
        if (!policy.ours(id)) await collect(id);
      });
      return;
    }
    if (typeof type === "string" && TURN_ENDS.has(type) && data.sessionID && data.sessionID === pane.root) {
      void enqueue(() => policy.collect());
    }
  };

  const stopDoorbell = watchDoorbell(bridge.dir, () => {
    if (pane.bound || pane.left) {
      void collectHere(true);
      return;
    }
    if (firstRing === "opening") return;
    firstRing = "pending";
    openOnRing();
  });

  // The pane moved to the session the user opened, or was left, and the deck
  // knows (follower.js): whatever waits belongs where the user is now.
  follower().onSettled((prompt) => {
    cancelOpening();
    // A verified prompt is already waiting to carry this brief, in turn.
    if (prompt) return;
    void collectHere(false);
  });

  /** The caller supplies only the boundary. The terminal determines
   * visibility, parentage and the recipient of the deck's mail.
   * @param {string} sessionID @param {boolean} afterTool @param {boolean} [roleMissing] */
  const boundary = async (sessionID, afterTool, roleMissing) => {
    if (sessionID !== pane.root || (afterTool && !policy.visible())) return "";
    const answer = await inTurn(async () =>
      ask(await pane.classify(sessionID), sessionID, afterTool ? "mail.ask.tool" : "mail.ask", roleMissing),
    ).catch(() => null);
    return answer ? answerText(answer) : "";
  };
  if (ownServer) await installMailHooks(context, boundary);

  return {
    onEvent,
    boundary,
    /** The user ran `/new` or `/clear` in the conversation on screen.
     * @param {import("./new-session.js").Left} left */
    began(left) {
      leaving = { ...left, at: Date.now() };
    },
    stop() {
      cancelOpening();
      stopDoorbell();
    },
  };
}

/**
 * A tool result's content as the model would get it — opencode's own
 * reading (normalizeContent, packages/core/src/tool/runtime.ts): a string is
 * one text part, an empty list falls back to the output, stringified.
 */
/** @param {ToolResult} result @returns {unknown[]} */
function contentOf(result) {
  const { content, output } = result;
  if (typeof content === "string") return [{ type: "text", text: content }];
  if (Array.isArray(content) && content.length > 0) return content;
  if (output === undefined) return [];
  return [{ type: "text", text: typeof output === "string" ? output : JSON.stringify(output) ?? "" }];
}

/** The mutation happens where OpenCode runs its hooks. Neither the user's
 * prompt nor a tool's result needs to cross the private channel.
 * @param {Context} context
 * @param {(sessionID:string, afterTool:boolean)=>Promise<string>} boundary */
export async function installMailHooks(context, boundary) {
  await context.session.hook("prompt", async (event) => {
    if (!event?.sessionID || typeof event.prompt?.text !== "string") return;
    if (event.metadata?.keepdeck === MAIL_METADATA.keepdeck) return;
    const text = await boundary(event.sessionID, false);
    if (text) event.prompt.text += "\n\n" + text;
  });
  await context.tool.hook("execute.after", async (event) => {
    if (!event?.sessionID || event.status !== "completed" || !event.result) return;
    const text = await boundary(event.sessionID, true);
    if (text) event.result = {
      ...event.result,
      content: [...contentOf(event.result), { type: "text", text }],
    };
  });
}
