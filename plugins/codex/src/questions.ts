import { asNonEmptyString, isJsonRecord, isQuestionState, reduceQuestionStatus, type AgentStatusEvent, type QuestionState,
  type StatusReduction, type TailWatch,
  parseInstant,
} from "@keepdeck/plugin-api";
import { endAsyncQuestions, foldAsyncQuestions, isAsyncQuestions, type AsyncQuestions } from "./asyncQuestions";

type Record = Readonly<{ [key: string]: unknown }>;
export interface DecoderState {
  /** The TUI owns the ending only while a root record is active. */
  readonly program?: "working" | "blocked";
  /** Whether the shared server has the main chat at work: in a turn, or
   * between two of a goal's. Absent while it says nothing. The terminal
   * speaks of the chat on screen, this never does. */
  readonly serverActive?: boolean;
  /** Stop ran while the terminal or the server owned the ending, and no
   * request followed. */
  readonly stopped?: boolean;
  /** What took the terminal off the running turn while the server had it at
   * work: the turn's own ending, seen before the server told, or a side chat.
   * A chat comes on screen as "idle" or "working", so only the first word
   * can be the turn's, and whatever follows it may be a side chat's. */
  readonly leftOn?: "done" | "error" | "side";
  /** A main prompt or sampling hook confirmed asyncQuestions.turn. A
   * PostToolUse hook on its own cannot identify the current request. */
  readonly confirmedTurn?: boolean;
  readonly contextAt?: number;
  readonly mode?: string;
  /** The questions the turn stands on, read from the rollout. */
  readonly questions?: QuestionState;
  /** The ones it runs on beside, read from the hooks. */
  readonly asyncQuestions?: AsyncQuestions;
}

/** Whether `value` is the state this decoder handed back last time — the
 * host returns it as `unknown`. */
export function decoderState(value: unknown): DecoderState | undefined {
  return (
    isJsonRecord(value) &&
    (value.program === undefined || value.program === "working" || value.program === "blocked") &&
    (value.serverActive === undefined || typeof value.serverActive === "boolean") &&
    (value.stopped === undefined || typeof value.stopped === "boolean") &&
    (value.leftOn === undefined || value.leftOn === "done" || value.leftOn === "error" || value.leftOn === "side") &&
    (value.confirmedTurn === undefined || typeof value.confirmedTurn === "boolean") &&
    (value.contextAt === undefined || typeof value.contextAt === "number") &&
    (value.mode === undefined || typeof value.mode === "string") &&
    (value.questions === undefined || isQuestionState(value.questions)) &&
    (value.asyncQuestions === undefined || isAsyncQuestions(value.asyncQuestions))
  ) ? value : undefined;
}

// RequestUserInput itself is transient in 0.153.2. The direct function call is
// persisted BEFORE executing/awaiting the tool, even with code mode enabled.
// Only Plan mode blocks; Default does not, and request_user_input_async is
// read from the hooks (asyncQuestions.ts). The
// collaboration mode it is read against rides the shared `turn_context`
// watch (turnContext.ts).
export const codexQuestionWatches: readonly TailWatch[] = [
  ...["request_user_input", "functions.request_user_input"].map((name): TailWatch => ({
    match: [{ key: "type", equals: "response_item" }, { key: "payload.type", equals: "function_call" },
      { key: "payload.name", equals: name }],
    keep: ["type", "timestamp", "payload.type", "payload.name", "payload.call_id"], lane: "status",
  })),
  { match: [{ key: "type", equals: "response_item" }, { key: "payload.type", equals: "function_call_output" }],
    keep: ["type", "timestamp", "payload.type", "payload.call_id"], lane: "status" },
];

/** Fold one report into the decoder: its rollout `record` or its `hook`, and
 * the `edge` read from it. `receivedAt` stamps what a hook without an edge
 * changes. */
export function codexQuestionStatus(
  previous: DecoderState | undefined,
  { record = null, hook = null, edge, receivedAt, confirmed = false }: {
    confirmed?: boolean;
    record?: Record | null; hook?: Record | null; edge: AgentStatusEvent | null; receivedAt: number;
  },
): StatusReduction {
  let state = previous;
  const at = parseInstant(record?.timestamp);
  if (record?.type === "turn_context" && at !== null && at >= (state?.contextAt ?? -Infinity)) {
    state = { ...state, contextAt: at, mode: asNonEmptyString(record["payload.collaboration_mode.mode"]) ?? undefined };
  }
  const id = asNonEmptyString(record?.["payload.call_id"]);
  let call;
  if (record?.type === "response_item" && id && at !== null) {
    if (record["payload.type"] === "function_call_output") call = { id, at, opening: false };
    else if (record["payload.type"] === "function_call" && state?.mode === "plan" &&
      at >= (state.contextAt ?? -Infinity) &&
      (record["payload.name"] === "request_user_input" || record["payload.name"] === "functions.request_user_input")) {
      call = { id, at, opening: true };
    }
  }
  const reduced = reduceQuestionStatus(state?.questions, edge, call);
  const ends = reduced.state?.ended === true && reduced.state !== state?.questions;
  if (state?.program && ends) state = { ...state, program: undefined };
  if (reduced.state !== state?.questions) state = { ...state, questions: reduced.state };
  const asked = state?.asyncQuestions;
  const asks = ends ? endAsyncQuestions(asked) : hook ? foldAsyncQuestions(asked, hook) : asked;
  if (asks !== asked) state = { ...state, asyncQuestions: asks };
  // In a goal the terminal keeps working across requests. The hook that
  // retires the previous questions also identifies the next request.
  const starts = edge?.kind === "turn-start" ||
    (edge?.kind === "turn-observed" && hook?.hook_event_name !== "Stop");
  if (state?.stopped && (ends || confirmed || starts)) state = { ...state, stopped: undefined };
  // A goal's next turn can begin behind the side chat.
  if (state?.leftOn && (ends || starts)) state = { ...state, leftOn: undefined };
  if (confirmed || starts || asks?.turn !== asked?.turn) {
    state = { ...state, confirmedTurn: confirmed };
  }
  const events = withAsyncWait(asked, state, reduced.events, receivedAt);
  return { kind: "status-reduction", state, events };
}

/**
 * The report's own edges, as the open async questions leave them.
 *
 * Other edges put the pane back to work — an approval given, a tool done, a
 * turn seen running — and know nothing of a question still open beside that
 * work. The pane waits on, so the wait is said in their place: said after
 * them, it would be a new wait, and the same question announced twice. While
 * the terminal reports a prompt, that prompt is what the user is looking at:
 * it stands, and the terminal's next "working" brings the question back.
 */
function withAsyncWait(
  before: AsyncQuestions | undefined,
  state: DecoderState | undefined,
  events: readonly AgentStatusEvent[],
  receivedAt: number,
): readonly AgentStatusEvent[] {
  const now = state?.asyncQuestions;
  if (!now || state?.program === "blocked") return events;
  const at = events[events.length - 1]?.at ?? receivedAt;
  if (now.open.size > 0) {
    const kept = events.filter(({ kind }) => kind !== "resumed" && kind !== "turn-observed");
    return kept.length < events.length || now.open !== before?.open
      ? [...kept, { kind: "waiting", at, reason: "question" }] : events;
  }
  const allClosed = (before?.open.size ?? 0) > 0 && !state?.questions?.calls.size;
  return allClosed ? [...events, { kind: "resumed", at, reason: "question" }] : events;
}
