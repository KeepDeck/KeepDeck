import { asNonEmptyString, isJsonRecord, isQuestionState, reduceQuestionStatus, type AgentStatusEvent, type QuestionState,
  type StatusReduction, type TailWatch,
  parseInstant,
} from "@keepdeck/plugin-api";

type Record = Readonly<{ [key: string]: unknown }>;
export interface DecoderState {
  /** The TUI owns the ending only while a root record is active. */
  readonly program?: "working" | "blocked";
  readonly contextAt?: number;
  readonly mode?: string;
  readonly questions?: QuestionState;
}

/** Whether `value` is the state this decoder handed back last time — the
 * host returns it as `unknown`. */
export function decoderState(value: unknown): DecoderState | undefined {
  return (
    isJsonRecord(value) &&
    (value.program === undefined || value.program === "working" || value.program === "blocked") &&
    (value.contextAt === undefined || typeof value.contextAt === "number") &&
    (value.mode === undefined || typeof value.mode === "string") &&
    (value.questions === undefined || isQuestionState(value.questions))
  ) ? value : undefined;
}

// RequestUserInput itself is transient in 0.153.2. The direct function call is
// persisted BEFORE executing/awaiting the tool, even with code mode enabled.
// Only Plan mode blocks; Default and request_user_input_async do not. The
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

export function codexQuestionStatus(previous: DecoderState | undefined, record: Record | null, edge: AgentStatusEvent | null): StatusReduction {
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
  if (state?.program && reduced.state?.ended && reduced.state !== state.questions) {
    state = { ...state, program: undefined };
  }
  if (reduced.state !== state?.questions) state = { ...state, questions: reduced.state };
  return { kind: "status-reduction", state, events: reduced.events };
}
