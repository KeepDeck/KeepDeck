import {
  asNonEmptyString,
  decodeStatusPayload,
  isJsonRecord,
  turnFailedEvent,
  unmatchedFailure,
  type AgentStatusEvent,
  type EventAttribution,
  type StatusNormalizer,
} from "@keepdeck/plugin-api";
import { isMailAsk, MAIL_ASK_EVENT, MAIL_TOOL_ASK_EVENT } from "./mail";
// What the plugin's own ready.js states as it starts — named once, in the
// plugin's dependency-free events module, for both sides of the process.
import { READY_EVENT } from "../resources/keepdeck-plugin/events.js";

/**
 * Whose report this is. The reporter forwards only the pane's own lifecycle
 * (its root's, and the dialogs that block the pane whoever raised them), so
 * those are the main agent's and move the pane. The courier's asks
 * (`mail.ask`, `mail.ask.tool`) say where the answer will land: `target` is `root`
 * when the session it will write into is the pane's root, `child` when it is
 * a subagent's, and anything else — an ask from an older courier, or a root
 * the client could not classify — names nobody. An ask is read as status only
 * for the compaction it may report of the pane's conversation.
 */
export const attributeOpencodeEvent = (payload: unknown): EventAttribution | null => {
  const decoded = decodeStatusPayload(payload);
  if (decoded?.source !== "hook") return null;
  const event = asNonEmptyString(decoded.event.type);
  if (!event) return null;
  if (!isMailAsk(event)) return { event, actor: "main", status: true };
  const target = decoded.event.target;
  const actor = decoded.reduced
    ? "unknown"
    : target === "root" ? "main" : target === "child" ? "child" : "unknown";
  return { event, actor, status: actor === "main" && typeof decoded.event.compacted === "number" };
};

/**
 * opencode's bus, read as turn-lifecycle edges.
 *
 * THE ONLY PLACE OPENCODE'S DIALECT IS TRANSLATED. The reporter inside the
 * agent's process forwards its events verbatim and answers only questions of
 * ADDRESS about them — whose conversation an event belongs to, and which of
 * the pane's turns — because the session tree, the process boundary and the
 * order in which messages were opened exist only there. What an event MEANS
 * is decided here, where a reading can be revised; a payload reduced a
 * process away cannot be.
 *
 * INTERRUPTS ARE DISTINGUISHABLE, and the comment that used to stand here
 * said the opposite. `MessageAbortedError` is a typed member of the error
 * union and arrives on every measured abort — 12 runs of 12, published BEFORE
 * the idle pair that follows it, by the CLI's own ordering. Reading every
 * error as a failure is what put `Failed: MessageAbortedError` on a pane whose
 * user had simply pressed Esc.
 *
 * ARRIVAL ORDER IS NOT ASSUMED. An abort states its error and its ending a
 * fraction of a millisecond apart, and the host keeps whichever lands first.
 * The reporter posts one at a time so the pair keeps the order the bus gave
 * it; nothing here depends on that, because a rule that has to ask who came
 * first is a rule with a race inside it.
 */
export const normalizeOpencodeStatus: StatusNormalizer = (
  payload,
  at,
  context,
) => {
  const decoded = decodeStatusPayload(payload);
  if (decoded?.source !== "hook") return null;
  const event = decoded.event;
  const properties = isJsonRecord(event.properties) ? event.properties : {};
  const session = asNonEmptyString(properties.sessionID);
  if (event.type === "session.error" || event.type === "session.execution.failed") {
    // Process-wide errors include plugin and skill failures. Only a named
    // session with a running request owns a provider outcome.
    if (!session || (context?.conversation !== undefined &&
      (session !== context.conversation || session !== context.state))) return unmatchedFailure(context?.state);
  }
  if (context?.conversation && session && session !== context.conversation &&
      typeof event.type === "string" && event.type.startsWith("session.")) return null;
  const started = (edge: AgentStatusEvent | null) => edge && context?.conversation !== undefined
    ? { kind: "status-reduction" as const, state: session === context.conversation ? session : undefined, events: [edge] }
    : edge;
  switch (event.type) {
    case MAIL_ASK_EVENT:
    case MAIL_TOOL_ASK_EVENT:
      // As old as the compaction, not as the ask: a turn that failed in
      // between stays failed.
      return typeof event.compacted === "number" ? { kind: "context-compacted", at: Math.min(at, event.compacted) } : null;
    case READY_EVENT:
      // Not an opencode event — opencode says nothing before a conversation
      // exists. The plugin's own word that the process is up and the TUI
      // waits for a prompt: both generations, fresh and resumed alike, the
      // only word a pane gets before its first turn.
      return { kind: "ready", at };
    case "session.status":
      return started(sessionStatusEdge(properties.status, at));
    case "session.idle":
      return { kind: "turn-end", at };
    case "session.error":
      return sessionErrorEdge(properties.error, at);
    case "message.updated":
      return finishedMessageEdge(properties.info ?? properties, at);
    case "permission.asked":
      return { kind: "waiting", at, reason: "permission" };
    case "question.asked":
      // The agent put a choice in front of the user and the turn is standing
      // on it — and NOTHING else on the bus says so: no idle, no status
      // change, the runner stays busy for as long as the dialog is up. Before
      // this edge the pane read "Working" while the terminal waited.
      return { kind: "waiting", at, reason: "question" };
    // opencode 2.x. The runner states a turn's start and its one ending
    // itself, so nothing has to be pieced together from a status and an idle.
    case "session.execution.started":
      return started({ kind: "turn-start", at });
    case "session.execution.succeeded":
      return { kind: "turn-end", at };
    case "session.execution.failed":
      return executionFailedEdge(properties.error, at);
    case "session.execution.interrupted":
      return executionInterruptedEdge(properties.reason, at);
    case "form.created":
      // 2.x's name for a question put to the user: the turn stands on it.
      return { kind: "waiting", at, reason: "question" };
    case "form.replied":
    case "form.cancelled":
    case "permission.replied":
    case "question.replied":
    case "question.rejected":
      // Every answer resumes, including the refusing ones. A denied tool call
      // is still a turn in flight — the model receives the refusal, says
      // something about it, and the turn ends through its own idle. Reading a
      // refusal as an ending would mint the end twice and read the user's
      // "no" as a breakdown.
      return { kind: "resumed", at };
    default:
      return null;
  }
};

/**
 * `session.status` carries the runner's state as an object of three kinds.
 *
 * `busy` is the only one that opens a turn. The `idle` kind is the first half
 * of a pair whose second half is the `session.idle` event — minting an ending
 * for both would close every turn twice.
 *
 * `retry` is a LIVE turn: the model call failed with something retryable, and
 * the same step is waiting to run again. No error event accompanies it — the
 * retry window is the only word the bus says about a turn that is stalling
 * rather than working. Dropped for now, deliberately and with the cost named:
 * the pane goes on reading "Working", which is true but incurious.
 */
function sessionStatusEdge(
  status: unknown,
  at: number,
): AgentStatusEvent | null {
  const kind = isJsonRecord(status) ? status.type : status;
  return kind === "busy" ? { kind: "turn-start", at } : null;
}

/**
 * What one error NAME means for the turn behind it.
 *
 * Three fates, not two. A turn can die, a turn can end without being broken,
 * and — the one that reading names as failures got wrong — a turn can carry
 * on: an overflowed context publishes its error and then compacts, with no
 * idle behind it, so calling that a failure announces the death of something
 * still running.
 *
 * A table rather than branches, so a name opencode adds later is a row here
 * and not a new shape of logic. An unknown name is a failure, which is the
 * honest default: the names below are the ones whose fates are known, and
 * everything else that reaches this event did break something.
 */
const NOT_A_FAILURE: Record<string, "interrupted" | "ended" | "alive"> = {
  // The user's hand, or any other — the name means "the fiber was
  // interrupted", which also covers an instance shutting down mid-turn.
  MessageAbortedError: "interrupted",
  // The provider refused the content. The turn is over and nothing is
  // broken; it ends through its own idle.
  ContentFilterError: "ended",
  // Published, then compaction runs and the SAME turn continues. No idle
  // follows this one.
  ContextOverflowError: "alive",
};

function sessionErrorEdge(error: unknown, at: number): AgentStatusEvent | null {
  const name = isJsonRecord(error) ? error.name : undefined;
  const fate = typeof name === "string" ? NOT_A_FAILURE[name] : undefined;
  if (fate === "interrupted") return { kind: "interrupted", at };
  // "ended" leans on the idle that follows; "alive" must not speak at all.
  if (fate !== undefined) return null;
  const data = isJsonRecord(error) ? error.data : undefined;
  const message = isJsonRecord(data) ? data.message : undefined;
  const status = isJsonRecord(data) ? data.statusCode : undefined;
  const reported = name === "APIError" && typeof status === "number" &&
    Number.isInteger(status) && status >= 100 && status <= 599;
  return turnFailedEvent(at, name, message, reported ? { httpStatus: status } : undefined);
}

/**
 * A finished assistant message, read for the ending that no event carries.
 *
 * An interrupt caught BETWEEN steps writes its name onto the message and
 * publishes no `session.error` at all — the idle pair still arrives, so
 * without this anchor that turn reads as an ordinary, successful Done. The
 * path is opencode's own code and not a guess — its finalizer for a message
 * interrupted outside the model stream publishes the rewritten message and
 * nothing else — and has still never been caught in the act on a live agent,
 * so the anchor stays written as insurance.
 *
 * WHICH TURN a record is about is settled before it reaches here: the
 * reporter forwards one only while it is still the pane's newest message.
 *
 * THE GUARD IS THE POINT. An ordinary turn also finishes, and it finishes
 * without an error — so an anchor that triggered on completion alone would
 * turn every honest ending into a false "Interrupted". Both halves are
 * required: finished, AND carrying a name.
 *
 * A name that is not about interruption is left alone. opencode keeps the
 * FIRST error a message was given, so a turn that was already failing when
 * the user cut it still carries the failure's name — and that is the truth
 * about it. The `session.error` published at the time already said so.
 */
function finishedMessageEdge(
  info: unknown,
  at: number,
): AgentStatusEvent | null {
  if (!isJsonRecord(info)) return null;
  const time = isJsonRecord(info.time) ? info.time : undefined;
  if (typeof time?.completed !== "number") return null;
  const error = isJsonRecord(info.error) ? info.error : undefined;
  if (error?.name === "MessageAbortedError") return { kind: "interrupted", at };
  return null;
}

/**
 * A 2.x turn that failed. The error is structured — `type` and `message` — and
 * an interrupt is not one of them: 2.x states it as its own event.
 */
function executionFailedEdge(error: unknown, at: number): AgentStatusEvent {
  const type = isJsonRecord(error) ? asNonEmptyString(error.type) : undefined;
  const message = isJsonRecord(error) ? asNonEmptyString(error.message) : undefined;
  return turnFailedEvent(at, type, message);
}

/**
 * A 2.x turn cut short, and why. `superseded` is no ending of the pane's
 * work: a newer prompt took the turn's place and opens its own, so saying
 * "interrupted" would flash a stop between two runs. The user's hand, a
 * shutdown and a watchdog's give-up all leave the pane stopped.
 */
function executionInterruptedEdge(reason: unknown, at: number): AgentStatusEvent | null {
  return reason === "superseded" ? null : { kind: "interrupted", at };
}
