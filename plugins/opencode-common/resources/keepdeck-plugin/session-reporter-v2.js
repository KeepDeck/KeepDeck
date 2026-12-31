// @ts-check
/**
 * KeepDeck session reporter on opencode 2.x — the 2.x twin of
 * session-reporter.js, started by opencode-v2.js.
 *
 * The same three jobs and a fourth, from 2.x's own events (packages/schema/
 * src/session-event.ts at v2.1.2):
 *  - BINDING: the pane's conversation, as `session.bound`. A root
 *    `session.created` names it; a resumed pane fires none, so its first
 *    session event does, through the pane session's ancestry. The session
 *    the user opens in the TUI moves it there (follower.js); leaving for
 *    the home screen lets it go (leaving.js) — and stops nothing, since 2.x
 *    runs a tab left behind to completion (user decision, task-436).
 *  - STATUS: the turn events, forwarded whole as `agent.status` — what they
 *    MEAN is read in plugins/opencode-common/src/status.ts, never here. 2.x calls the
 *    payload `data`; it travels as `properties`, the shape 1.x gave it.
 *  - USAGE: `agent.report` in the shape 1.x sends. Each model step of the
 *    pane's conversation and its subagents is a call: its model and dispatch
 *    time from `session.step.started`, its tokens from the
 *    `session.step.ended` (or a `session.step.failed` that was billed) of the
 *    same assistant message. A step that began before this process, or before
 *    the pane moved to its conversation, has its start asked for. One that
 *    ENDS while no plugin process runs is reported by nobody. The context in
 *    use is the root's last finished step; the window, from the model catalog.
 *  - MODEL: what the pane's conversation runs on, in an `agent.report` of its
 *    own: the session's `model` as it is bound, then each
 *    `session.model.selected`. A session with no model of its own runs on the
 *    default, which only its steps name. A pick in the TUI is a draft until
 *    the next prompt, and opencode tells of it then.
 *
 * Best-effort throughout: nothing here may break the user's session.
 */
import { follower } from "./follower.js";
import { makeEnvelope, publish as publishEnvelope } from "./keepdeck-bridge.js";
import { createLeaving } from "./leaving.js";
import {
  boundReport,
  createWindowCache,
  skipsApprovals,
  tokenCounts,
  usageReport,
} from "./pane-report.js";

/** @typedef {{ dir: string, pane: string, token: string, socket: string }} Bridge */
/** @typedef {{ root: string | undefined, left: string | undefined, bound: boolean, classify: (id: string) => Promise<"root" | "child" | "unknown">, rootOf: (id: string) => string, chain: (id: string) => Array<[string, string]>, sameConversation: (id: string, other: string) => Promise<boolean>, note: (child: string, parent: string) => void, newGeneration: (id: string) => boolean, bindFromChain: (id: string, keep?: Array<[string, string]>) => boolean, concernsPane: (id: string) => boolean, detach: () => boolean }} Pane */
/** @typedef {{ id?: string, providerID?: string, variant?: string }} Model */
/** @typedef {{ input?: number, output?: number, reasoning?: number, cache?: { read?: number, write?: number } }} Tokens */
/** @typedef {{ content?: unknown, output?: unknown }} ToolResult */
/** @typedef {{ id?: string, requestID?: string, sessionID?: string, parentID?: string, assistantMessageID?: string, started?: number, model?: Model, tokens?: Tokens, cost?: number, prompt?: { text?: string }, metadata?: Record<string, unknown>, status?: string, result?: ToolResult }} EventData */
/** @typedef {import("./pane-report.js").Step} Step */
/** @typedef {{ type?: string, created?: number, data?: EventData, durable?: { aggregateID?: string, seq?: number } }} BusEvent */
/** @typedef {{ type?: string, model?: Model, time?: { created?: number, completed?: number } }} Message */
/** @typedef {{ model: { list: () => Promise<{ data?: Array<{ providerID: string, id: string, limit?: { context?: number } }> }> }, session: { get: (query: { sessionID: string }) => Promise<{ agent?: unknown, model?: unknown } | undefined>, message?: { get: (query: { sessionID: string, messageID: string }) => Promise<unknown> }, create: (query: Record<string, unknown>) => Promise<{ id?: string } | undefined>, synthetic: (input: { sessionID: string, text: string, resume: boolean }) => Promise<unknown>, prompt: (input: { sessionID: string, text: string, metadata: Record<string, unknown> }) => Promise<unknown>, hook: (name: string, handler: (event: EventData) => Promise<void>) => Promise<unknown> }, tool: { hook: (name: string, handler: (event: EventData) => Promise<void>) => Promise<unknown> } }} Context */

/** @param {{ context: Context, bridge: Bridge, pane: Pane }} input */
export async function startReporterV2({ context, bridge, pane }) {
  /** Whether this pane skips approval prompts (pane-report.js). */
  const SKIPS_APPROVALS = skipsApprovals();

  /** @param {string} type @param {Record<string, unknown>} payload */
  const publish = (type, payload) => {
    publishEnvelope(bridge, makeEnvelope(bridge, type, payload));
  };

  /** Each step under way, by its assistant message: what it runs on and when
   * it was sent. A retry sends the same message again — the latest send is
   * the step that ends next.
   * @type {Map<string, { model: Model | undefined, started: number | undefined }>} */
  const openSteps = new Map();
  /** The root's last finished step: what its context holds now.
   * @type {Tokens | undefined} */
  let lastStep;
  /** The model the root's latest step ran on: `{ id, providerID }`.
   * @type {Model | undefined} */
  let model;
  let sequence = 0;
  /** What the conversation served is known to run on: nothing yet, the
   * default for want of a model of its own, or its own. A new object for each
   * one bound, and none once the pane let go of it or this reporter stopped: a
   * read answered after that is dropped.
   * @type {{ source?: "default" | "own" } | undefined} */
  let running;
  /** The conversation this reporter is bound to and set up for.
   * @type {string | undefined} */
  let servedRoot;
  /** Whether it has bound any: every later one is the pane's conversation
   * continuing, never a second startup. */
  let servedAny = false;

  /** A conversation this reporter is not serving: bind it, and start its
   * spend from nothing. `/new` is the pane's conversation continuing under a
   * new id; `switched`, the user opened it in the TUI. */
  /** @param {boolean} [switched] */
  const serve = (switched = false) => {
    const root = pane.root;
    if (root === undefined || root === servedRoot) return;
    const continuing = servedAny;
    servedRoot = root;
    servedAny = true;
    openSteps.clear();
    lastStep = undefined;
    model = undefined;
    sequence = 0;
    running = {};
    publish("session.bound", boundReport(root, continuing, switched));
    void askModel(root, running);
    // The deck starts a conversation it is newly told of from calm: a
    // required ask standing in it is said again.
    waitTold = false;
    tellWait();
  };

  /** @param {Model} runsOn */
  const reportModel = (runsOn) => publish("agent.report", { sessionId: servedRoot, model: runsOn });

  /** Ask the conversation just bound what it runs on. A selection heard
   * meanwhile is the newer word. One with no model of its own runs on the
   * default, which a step may have named by now.
   * @param {string} sessionID @param {NonNullable<typeof running>} asked */
  const askModel = async (sessionID, asked) => {
    try {
      const found = await context.session.get({ sessionID });
      if (!found || running !== asked || asked.source) return;
      const own = /** @type {Model | undefined} */ (found.model);
      asked.source = own ? "own" : "default";
      const runsOn = own ?? model;
      if (runsOn) reportModel(runsOn);
    } catch {
      // Nothing is said: a later selection will say it.
    }
  };

  /** Whether the TUI reports its screen — then the screen, not the bus,
   * says which conversation an unbound pane has (follower.js): 2.x runs the
   * tabs left behind, and on the home screen after `/new` the pane has none,
   * whichever background tab speaks. */
  const screenDecides = () => follower().screen().kind !== "unknown";

  /** Bind through the evidence of any session this pane's process names —
   * the way a resumed pane, which fires no root `session.created`, is found.
   * Only while nobody reports the screen. */
  /** @param {string | undefined} sessionID */
  const bindThrough = async (sessionID) => {
    if (!sessionID) return;
    if (!pane.bound && !screenDecides()) {
      await pane.classify(sessionID);
      pane.bindFromChain(pane.rootOf(sessionID), pane.chain(sessionID));
    }
    serve();
  };

  /** The pane's conversation a session belongs to — the root itself or one
   * of its subagents, whose asks the TUI shows under it
   * (packages/tui/src/routes/session/index.tsx:220-229 at v2.5.1) — or
   * undefined for a tab the pane does not show. The same test as a turn
   * event's, asked of the session's root.
   * @param {string | undefined} sessionID */
  const conversationOf = (sessionID) => {
    if (!sessionID) return undefined;
    const root = pane.rootOf(sessionID);
    return pane.concernsPane(root) && (pane.bound || !screenDecides()) ? root : undefined;
  };

  /** The asks of a pane that skips approvals which a person must still
   * answer, by request id, whichever tab asked. A managed policy marks such
   * an ask `required`, and the TUI answers every ask for itself but that one
   * (packages/core/src/permission.ts:307-319,
   * tui/src/routes/session/index.tsx:309-319 at v2.5.1).
   * @type {Map<string, EventData>} */
  const requiredAsks = new Map();
  /** Execution positions in each session's own log. A tab can keep running
   * while another is shown, and a child has its own asks and sequence.
   * @type {Map<string, { seq: number, openStart: boolean }>} */
  const lastExecution = new Map();
  /** Whether the deck was told the pane waits on one of them. */
  let waitTold = false;

  /** Tell the deck whether the pane waits on a required ask, when that
   * changed: whether one stands in the conversation on screen — the TUI
   * shows a tab's asks only while it is open — however the change came: an
   * ask, its reply, a turn that ended without one, another tab opened.
   * Never per event: one reply among several asks ends no wait, and a
   * background tab's ask or reply changes nothing on screen.
   * @param {EventData} [answer] the reply that changed it, if one did */
  const tellWait = (answer) => {
    const standing = [...requiredAsks.values()].find((ask) => conversationOf(ask.sessionID));
    if (standing && !waitTold) publish("agent.status", { event: { type: "permission.asked", properties: standing } });
    if (!standing && waitTold) {
      publish("agent.status", { event: { type: "permission.replied", properties: answer ?? {} } });
    }
    waitTold = !!standing;
  };

  /** A pane that skips approvals hears its approval events here.
   * @param {string} type @param {EventData} data */
  const approvalHeard = (type, data) => {
    if (type === "permission.asked") {
      if (data.metadata?.required === true && data.id && data.sessionID) requiredAsks.set(data.id, data);
    } else if (data.requestID) {
      requiredAsks.delete(data.requestID);
    }
    tellWait(type === "permission.replied" ? data : undefined);
  };

  /** A session's turn is over, in any tab: its asks and its subagents' went
   * with it — an interrupted ask vanishes without a reply
   * (packages/core/src/permission.ts:363-374).
   * @param {string} sessionID */
  const turnEnded = (sessionID) => {
    /** @type {EventData | undefined} */
    let gone;
    for (const [request, ask] of requiredAsks) {
      if (!ask.sessionID || (ask.sessionID !== sessionID && pane.rootOf(ask.sessionID) !== sessionID)) continue;
      requiredAsks.delete(request);
      gone = { sessionID: ask.sessionID, requestID: request };
    }
    if (gone) tellWait(gone);
  };

  /** Reject replays before touching asks or publishing. Two ordered starts
   * mean the first turn ended even if its ending has yet to arrive.
   * @param {string} sessionID @param {boolean} started @param {BusEvent["durable"]} durable */
  const acceptExecution = (sessionID, started, durable) => {
    const previous = lastExecution.get(sessionID);
    const seq = durable?.seq;
    if (
      typeof sessionID === "string" && durable?.aggregateID === sessionID &&
      typeof seq === "number" && Number.isSafeInteger(seq) && seq >= 0
    ) {
      if (previous && seq <= previous.seq) return false;
      if (started && previous?.openStart) turnEnded(sessionID);
      lastExecution.set(sessionID, { seq, openStart: started });
    } else if (previous) {
      // Keep the known position, but we can no longer prove which turn is open.
      previous.openStart = false;
    }
    if (!started) turnEnded(sessionID);
    return true;
  };

  /** Whose turn event this is — the only question answered on this side. */
  /** @param {string} type @param {EventData} data */
  const belongsHere = (type, data) => {
    if (type.startsWith("session.execution.")) {
      return !!data.sessionID && pane.concernsPane(data.sessionID) && (pane.bound || !screenDecides());
    }
    if (type === "permission.asked" || type === "permission.replied") return !SKIPS_APPROVALS;
    // A form parks the terminal whichever session put it up (see the 1.x
    // reporter's questions): the pane is waiting either way.
    return type === "form.created" || type === "form.replied" || type === "form.cancelled";
  };

  // The model catalog answers `{ location, data: [...] }` on 2.1.2
  // (measured, task-375).
  const contextWindow = createWindowCache(async () => {
    const listed = await context.model.list();
    return (Array.isArray(listed?.data) ? listed.data : []).map((entry) => ({
      providerID: entry.providerID,
      modelID: entry.id,
      window: entry.limit?.context,
    }));
  });

  /** The conversation's context, once the root has finished a step, and the
   * steps given. */
  /** @param {Step[]} steps */
  const report = async (steps) => {
    if (!servedRoot || (!lastStep && steps.length === 0)) return;
    const turn = lastStep;
    publish(
      "agent.report",
      usageReport({
        sessionId: servedRoot,
        sequence: ++sequence,
        windowTokens: turn ? await contextWindow(model?.providerID, model?.id) : undefined,
        lastTurn: turn ? tokenCounts(turn) : undefined,
        steps,
      }),
    );
  };

  /** The step that ended at `ended`, as its message has it: opencode keeps a
   * step's start there, and saves the message before it tells of the end
   * (packages/core/src/session/message-updater.ts at v2.5.1). A retry writes
   * its own start over it, so the start is this step's only while the message
   * was completed by this very end. Undefined where that cannot be told.
   * @param {string} sessionID @param {string} messageID @param {number | undefined} ended */
  const askStep = async (sessionID, messageID, ended) => {
    if (typeof ended !== "number") return undefined;
    try {
      const message = /** @type {Message | undefined} */ (await context.session.message?.get({ sessionID, messageID }));
      if (message?.type !== "assistant" || message.time?.completed !== ended) return undefined;
      return { model: message.model, started: message.time.created };
    } catch {
      return undefined;
    }
  };

  /** A step that ended billed at `ended`, as a call: one per send, so a
   * retried step that was billed twice is two calls. None without its start:
   * a made-up id could count a call twice. */
  /** @param {string} sessionID @param {EventData} data @param {number | undefined} ended @returns {Promise<Step | undefined>} */
  const stepOf = async (sessionID, data, ended) => {
    const id = data.assistantMessageID;
    const opened = id ? openSteps.get(id) : undefined;
    if (id) openSteps.delete(id);
    if (!id || !data.tokens) return undefined;
    const { model: ran, started } = opened ?? (await askStep(sessionID, id, ended)) ?? {};
    if (!ran?.id || !ran.providerID || typeof started !== "number") return undefined;
    return {
      id: `${id}@${started}`,
      sessionID,
      providerID: ran.providerID,
      modelID: ran.id,
      created: started,
      tokens: data.tokens,
    };
  };

  /** @param {BusEvent} event */
  const handle = async (event) => {
    const type = event?.type;
    const data = event?.data ?? {};
    if (typeof type !== "string") return;

    if (type === "session.created") {
      if (!data.sessionID) return;
      if (data.parentID) {
        pane.note(data.sessionID, data.parentID);
        await bindThrough(data.parentID);
        return;
      }
      pane.newGeneration(data.sessionID);
      serve();
      return;
    }

    if (SKIPS_APPROVALS && (type === "permission.asked" || type === "permission.replied")) {
      approvalHeard(type, data);
      return;
    }
    if (type.startsWith("session.execution.") && data.sessionID) {
      if (!acceptExecution(data.sessionID, type === "session.execution.started", event.durable)) return;
    }

    if (belongsHere(type, data)) {
      if (type.startsWith("session.execution.")) await bindThrough(data.sessionID);
      publish("agent.status", { event: { type, properties: data } });
      return;
    }

    // A selection binds nothing: only the conversation served counts.
    if (type === "session.model.selected") {
      if (!running || data.sessionID !== servedRoot || !data.model) return;
      running.source = "own";
      reportModel(data.model);
      return;
    }

    if (type === "session.step.started" || type === "session.step.ended" || type === "session.step.failed") {
      await bindThrough(data.sessionID);
      const sessionID = data.sessionID;
      // The pane's conversation and its subagents spend; others do not. Only
      // the conversation's own steps say what its context holds.
      if (!sessionID || !pane.root || !(await pane.sameConversation(sessionID, pane.root))) return;
      const ownStep = sessionID === pane.root;
      if (type === "session.step.started") {
        if (data.assistantMessageID) {
          openSteps.set(data.assistantMessageID, { model: data.model, started: data.started });
        }
        if (ownStep) {
          model = data.model;
          if (running?.source === "default" && model) reportModel(model);
        }
        return;
      }
      const step = await stepOf(sessionID, data, event.created);
      const context = ownStep && type === "session.step.ended";
      if (context) lastStep = data.tokens;
      if (step || context) await report(step ? [step] : []);
    }
  };

  // A pane resumed into a known session is bound from the start
  // (opencode-v2.js): the deck hears of it now, not at its first event.
  serve();

  // opencode does not wait on a subscriber: one queue keeps two events'
  // async work from interleaving, and an older report from landing last.
  /** @type {Promise<unknown>} */
  let queue = Promise.resolve();
  /** @param {() => Promise<unknown>} job */
  const enqueue = (job) => {
    queue = queue.then(job).catch(() => {});
    return queue;
  };

  // The user went home (`/new`): the pane lets go of the conversation at
  // once — no interrupt, the tab runs on. Coming back to it later binds it
  // afresh, so it is no longer the one served.
  const leaving = createLeaving({
    pane,
    publish,
    enqueue,
    onLetGo: () => {
      servedRoot = undefined;
      running = undefined;
      waitTold = false;
    },
  });
  follower().onLeave(leaving.leave);

  // The user opened another session in the TUI: the binding first, as one
  // job in this queue, so the deck hears of it before any of its events.
  follower().onMove((sessionID) =>
    enqueue(async () => {
      pane.newGeneration(sessionID);
      serve(true);
    }),
  );

  return {
    /** @param {BusEvent} event */
    onEvent: (event) => {
      void enqueue(() => handle(event));
    },
    stop: () => {
      running = undefined;
    },
  };
}
