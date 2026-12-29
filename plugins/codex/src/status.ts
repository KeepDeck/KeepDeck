import protocol from "./protocol.json";
import {
  actorFromFields,
  additionalContextReply,
  asNonEmptyString,
  decodeStatusPayload,
  frameTeammateMail,
  isJsonRecord,
  turnFailedEvent,
  unmatchedFailure,
  type AgentStatus,
  type AgentStatusEvent,
  type EventAttribution,
  type MailChannel,
  type MailReplyRenderer,
  type StatusNormalizer,
} from "@keepdeck/plugin-api";
import { codexRecords } from "./tail";
import { codexQuestionStatus, decoderState, type DecoderState } from "./questions";
import { answersRunningTurn, namesRunningTurn } from "./asyncQuestions";
import { codexModeEdge } from "./mode";
import { releasedSince } from "@keepdeck/plugin-api";

/** The host has already attributed the report. Keep Stop available to
 * mail without allowing a pending role to create a new turn. */
export function codexRoleContext(event: Record<string, unknown>) {
  const name = event.hook_event_name;
  if (name !== "SessionStart" && name !== "UserPromptSubmit" && name !== "PostToolUse") return null;
  if (asNonEmptyString(event.agent_id) || asNonEmptyString(event.agent_type)) return null;
  const conversation = asNonEmptyString(event.session_id);
  return conversation ? { conversation, compacted: name === "SessionStart" && event.source === "compact" } : null;
}

/**
 * The release at which codex replaced its hook-output schema.
 *
 * Read out of the shipped 0.147 binary's own wire structs
 * (`StopCommandOutputWire`, `UserPromptSubmitHookSpecificOutputWire`): the
 * shared output fields are `decision` / `reason` / `hookSpecificOutput`, the
 * hook-specific ones `hookEventName` / `additionalContext`, camelCase
 * throughout — the same schema claude uses. The four names the older
 * releases wanted (`should_block`, `block_reason`, `continuation_fragments`,
 * `additional_context`) appear NOWHERE in that binary.
 */
const HOOK_SCHEMA_CHANGED_AT: readonly number[] = [0, 147, 0];

/**
 * Whether this install wants the pre-0.147 schema.
 *
 * An unknown version answers FALSE — the current schema is the one that
 * works on every install anyone is running today, and a probe can come back
 * empty for reasons that have nothing to do with the release. Guessing "old"
 * on no evidence would break the working case to serve a retired one.
 */
function wantsLegacySchema(cliVersion: string | null): boolean {
  return releasedSince(cliVersion, HOOK_SCHEMA_CHANGED_AT) === false;
}

/**
 * ⚠️ DELETE ME once 0.147 is the floor we support.
 *
 * The schema codex accepted before 0.147: `should_block` keeps the turn
 * alive and the continuation fragment is what the model reads next;
 * `additional_context` spills into the prompt. Every one of these names is
 * gone from the current binary, so this path exists only for someone who has
 * not updated. When the old releases stop mattering, this function, its
 * branch in [`renderCodexMail`], and [`HOOK_SCHEMA_CHANGED_AT`] all go
 * together and the renderer becomes a plain switch again.
 */
function renderLegacyCodexMail(
  hookEventName: unknown,
  text: string,
): string | null {
  switch (hookEventName) {
    case "Stop":
      return JSON.stringify({
        should_block: true,
        block_reason: "a teammate wrote to you",
        continuation_fragments: [{ text }],
      });
    case "UserPromptSubmit":
      return JSON.stringify({ additional_context: text });
    default:
      // `PostToolUse` deliberately included: whether the retired schema
      // carried mail on it was never measured, and guessing a shape here is
      // the one failure mode this whole function exists to avoid — codex
      // refuses the entire answer and prints the refusal into the pane. An
      // install this old keeps its mail for a turn boundary, which is where
      // it went before any of this, and pays a round trip per tool call for
      // the refusal. That cost buys nothing, and it is the price of not
      // inventing a schema for a release nobody here can test against.
      return null;
  }
}

/**
 * Messages waiting for this pane, in the shape THIS install's codex accepts.
 *
 * The schema is a property of the release, not of the CLI, so the version
 * decides — see [`HOOK_SCHEMA_CHANGED_AT`]. Getting it wrong is not a soft
 * failure: codex refuses the whole answer, prints "hook returned invalid
 * user prompt submit JSON output" into the pane, and the teammate learns
 * nothing. That is exactly how the old shape was caught still shipping.
 *
 * `Stop` blocks and continues: the turn stays alive and `reason` is what the
 * model reads next, so a teammate's words arrive without anyone paying for a
 * fresh wake. codex refuses a block with an empty reason, which the text
 * below never is.
 *
 * `UserPromptSubmit` spills additional context into the session the user
 * just addressed, which is where mail that arrived while the pane sat idle
 * belongs.
 *
 * `PostToolUse` is the MID-TURN one, and the reason a person can correct a
 * working agent through mail instead of typing over their own half-written
 * message. It takes the same `additionalContext` envelope, under its own
 * event name — codex's generated schema
 * (`hooks/schema/generated/post-tool-use.command.output.schema.json`) allows
 * exactly `hookEventName` + `additionalContext`, and codex's own source
 * calls what comes back "model-facing hook feedback". This renderer used to
 * refuse the event on the belief that it read nothing back; that belief was
 * wrong, and it cost the mid-turn channel for as long as it stood.
 *
 * Its COST is real and worth stating: codex fires this once per TOOL CALL,
 * not once per model request the way claude's `PostToolBatch` does, so a
 * tool-heavy turn buys a round trip per call. The deck answers in
 * milliseconds when there is no mail, which is what makes that affordable.
 *
 * ⚠️ codex renders a history cell for a hook that PRINTS, so a delivery is
 * visible in the transcript. That is a cosmetic cost paid only when there
 * is actually mail — the reporter stays silent on every other turn — and it
 * is the honest trade for an envelope the model can tell apart from its
 * user's own words.
 */
/**
 * The events armed to ASK, declared beside the renderer that answers them.
 *
 * The two must agree and nothing else would notice them disagreeing: armed
 * but not rendered burns the hook's whole wait on every fire and takes
 * messages out of the queue to put them straight back; rendered but not
 * armed leaves that event's mail to a paid terminal nudge. Both silent.
 *
 * `SessionStart` fires before any turn — a session starting or resumed — so
 * it takes standing context, and leaves work to the turn that acts on it.
 */
export const CODEX_MAIL_CHANNELS: readonly MailChannel[] = protocol.mailChannels;

/**
 * Whose report this is. A subagent's hook carries `agent_id` and
 * `agent_type`; the main agent's carries neither — and `session_id` is the
 * SHARED thread id, so it tells nothing apart (verified live on 0.163.0: a
 * child's UserPromptSubmit and PostToolUse reach this reporter with the
 * root's session id and process group).
 *
 * A subagent's report never moves the pane: its prompt is not the pane's
 * turn, and it ends with `SubagentStop`, which is not armed. A report nobody
 * can attribute — one the reporter cut down to its name — keeps moving the
 * pane as before: a stranded Stop is the failure the reduction exists to
 * prevent.
 */
export const attributeCodexEvent = (payload: unknown): EventAttribution | null => {
  if (decodeServiceStatus(payload)) return { event: null, actor: "main", status: true };
  const decoded = decodeStatusPayload(payload);
  if (!decoded) return null;
  if (decoded.source === "record") return { event: null, actor: "main", status: true };
  const event = asNonEmptyString(decoded.event.hook_event_name);
  if (!event) return null;
  const actor = actorFromFields(decoded.event, decoded.reduced, CODEX_HOOK_ACTOR_FIELDS);
  return { event, actor, status: actor !== "child" };
};

/** What the shared server says of one thread, whole in every report.
 * `active` is null once it can no longer tell: the connection is gone or the
 * pane has another thread. So it is after an error: codex calls the thread
 * failed for one the turn gets over too, and does not say when that turn ends.
 * A goal keeps the thread at work between its turns, where the server has it
 * idle for a moment. */
function decodeServiceStatus(payload: unknown): { session: string; active: boolean | null } | null {
  if (!isJsonRecord(payload) || payload.kind !== "service.status" || payload.event !== undefined) return null;
  const session = asNonEmptyString(payload.session);
  const { active } = payload;
  if (!session || (active !== null && typeof active !== "boolean")) return null;
  if (active !== false) return { session, active };
  return { session, active: payload.goalActive === true || (payload.systemError === true ? null : false) };
}

/** Where codex's hook payloads name who raised them — the fields its hooks
 * share with claude's: `agent_id` for a subagent, `session_id` for all. */
const CODEX_HOOK_ACTOR_FIELDS = { childId: "agent_id", sessionId: "session_id" } as const;

export const renderCodexMail: MailReplyRenderer = (input) => {
  const mail = frameTeammateMail(input.messages, input.waiting);
  const text = input.role ? [input.role, mail].filter(Boolean).join("\n") : mail;
  const event = input.event.hook_event_name;
  if (wantsLegacySchema(input.cliVersion)) {
    return renderLegacyCodexMail(event, text);
  }
  switch (event) {
    case "Stop":
      return JSON.stringify({ decision: "block", reason: text });
    case "UserPromptSubmit":
    case "SessionStart":
    case "PostToolUse":
      // The same envelope under each event's own name, which is what
      // codex's schema for each allows. PostToolUse is the mid-turn door:
      // the turn keeps running and the words are context the model reads on
      // its next request. SessionStart is the one after a compaction: an
      // automatic one inside a turn drains it before the continuing request
      // (verified live on 0.163.0), so the briefing the compaction re-states
      // is in front of the model before it works on.
      return additionalContextReply(event, text);
    default:
      // The other events read nothing back; printing there would leave a
      // history cell for no effect.
      return null;
  }
};

function continuesFromReply(reply?: string): boolean {
  if (!reply) return false;
  try {
    const output: unknown = JSON.parse(reply);
    if (!isJsonRecord(output) || output.continue === false) return false;
    return (output.decision === "block" && typeof output.reason === "string" && output.reason.trim() !== "") ||
      (output.should_block === true && typeof output.block_reason === "string" && output.block_reason.trim() !== "");
  } catch {
    return false;
  }
}

/**
 * codex's turn-lifecycle payloads → status edges. The reporter wraps each
 * hook payload verbatim under `event`; fields live-verified on 0.145/0.146.
 *
 * API-error turns have no terminal failure hook. The rollout's
 * task_complete.error supplies that ending (verified on 0.153.2). Native
 * Interrupt exists in that version too; this plugin keeps its cross-version
 * fallback, which arrives from the host's
 * rollout tailer as `kind: "store.record"` (marker = a record of TYPE
 * `turn_aborted`, so assistant text can't trip it), stamped with the
 * marker's own time. EVERY abort reason maps to `interrupted`, not just
 * the user's Esc: an aborted turn did not complete, and `turn-end` would
 * announce "finished" for a turn that was cut — the smaller lie is a
 * quiet "Interrupted" (whose announce is suppressed by design). In the
 * common non-Esc case ("replaced") a new turn's own edge follows at once
 * and settles the display anyway.
 *
 * UserPromptSubmit/Stop remain low-latency bookends. Blocking questions need
 * the rollout's mode plus correlated function_call/output, decoded separately
 * in questions.ts; the ones a turn runs on beside come through these hooks
 * (asyncQuestions.ts). The transient RequestUserInput event is not persisted.
 *
 * No hook says that the user is asked for an approval. PermissionRequest
 * runs BEFORE codex chooses who answers — a hook, its automatic reviewer or
 * the user — and its payload is the same for all of them (read in 0.180.0).
 * PostToolUse does not end a wait either: the tool may have run beside the
 * one still asked about, and a refused one reports nothing. The terminal
 * reports the displayed chat's prompt. A shared service can separately
 * announce an approval for the bound conversation.
 */
const readCodexStatus = (
  payload: unknown,
  at: number,
  state: DecoderState | undefined,
  context?: { readonly reply?: string },
): AgentStatusEvent | null => {
  const decoded = decodeStatusPayload(payload);
  if (!decoded) return null;
  if (decoded.source === "record") {
    // A rollout record the host carried because THIS plugin's watch named
    // it. The host did not read it: it compared two keys, one of them a
    // level down, and copied two fields. What it means is decided here.
    return codexRecords.read(decoded.record);
  }
  switch (decoded.event.hook_event_name) {
    case "UserPromptSubmit":
      // An answer to a question the turn runs on beside starts nothing. Nor
      // does a prompt while the terminal speaks for the chat: started over
      // its open prompt, the turn would hide it, and codex says "blocked" once.
      return state?.program || answersRunningTurn(state?.asyncQuestions, decoded.event)
        ? null : { kind: "turn-start", at };
    case "PreModelRequest":
      // Automatic turns can start without a prompt. Sampling repeats for
      // tools and retries, and must never reset a live turn or its question.
      if (decoded.event.kind !== "sampling" || state?.program || state?.questions?.ended === false) return null;
      return { kind: "turn-observed", at };
    case "Stop":
      // Codex asks for mail at every Stop, even between two /goal turns.
      // While the terminal reports work it alone knows the final boundary,
      // and behind a side chat the server does.
      if (state?.program || state?.serverActive) return null;
      if (continuesFromReply(context?.reply)) return { kind: "turn-observed", at };
      return { kind: "turn-end", at };
    case "PostCompact":
      // The context was rebuilt — what retires a recorded failure, as it
      // does for claude's compaction. A manual `/compact` reports it at once.
      return { kind: "context-compacted", at };
    case "SessionStart":
      // The same rebuild, from the hook that can carry its re-stated
      // briefing: announced by this report, the briefing is queued before
      // the report's own ask is answered. PostCompact has already said it
      // for an automatic compaction; a second announcement re-states the
      // same standing context, which supersedes itself in the queue. A
      // manual `/compact` defers this hook to the next turn, where the
      // announcement is no longer news but the delivery still is. The other
      // sources are a session at its prompt and mint nothing.
      return decoded.event.source === "compact" ? { kind: "context-compacted", at } : null;
    case "Interrupt":
      // The user's Esc on the main thread (codex runs it for no subagent),
      // the same edge the rollout's turn_aborted reports later.
      return { kind: "interrupted", at };
    default:
      return null;
  }
};

/** The server's word moves the pane only where nobody else will: the terminal
 * has left the main turn for a side chat, and no hook knows that turn. */
function foldServerStatus(previous: DecoderState | undefined, active: boolean | null, at: number) {
  const state: DecoderState = { ...previous, serverActive: active ?? undefined };
  const left = !active && !state.program && state.questions?.ended === false;
  return codexQuestionStatus(state, { edge: left ? endingLeftBehind(state, active, at) : null, receivedAt: at });
}

function endingLeftBehind(state: DecoderState, active: boolean | null, at: number): AgentStatusEvent | null {
  // Stop is the turn's own word, the terminal's may be a side chat's.
  if (state.stopped) return { kind: "turn-end", at };
  const over = active === false;
  if (state.leftOn === "error" && (over || !state.confirmedTurn)) return turnFailedEvent(at, "unknown", undefined);
  // Not every turn that completes runs Stop: a refused prompt does not.
  if (state.leftOn === "done" && over) return { kind: "turn-end", at };
  // Otherwise Interrupt or the rollout's failure is still to come, and those
  // tell the two apart.
  if (state.confirmedTurn) return null;
  return { kind: over ? "turn-end" : "interrupted", at };
}

export const normalizeCodexStatus: StatusNormalizer = (payload, at, context) => {
  const server = decodeServiceStatus(payload);
  if (server) {
    return context?.conversation && server.session !== context.conversation
      ? null : foldServerStatus(decoderState(context?.state), server.active, at);
  }
  const decoded = decodeStatusPayload(payload);
  const record = decoded?.source === "record" ? decoded.record : null;
  const state = decoderState(context?.state);
  const hook = decoded?.source === "hook" ? decoded.event : null;
  const session = asNonEmptyString(hook?.session_id);
  if (context?.conversation && session && session !== context.conversation) return null;
  const id = asNonEmptyString(record?.["payload.turn_id"] ?? hook?.turn_id);
  const type = record?.["payload.type"];
  const current = state?.asyncQuestions?.turn;
  // Reject before folding questions. Receipt time cannot identify a turn.
  if (type === "task_complete" && isJsonRecord(record?.["payload.error"]) &&
    (!id || !state?.confirmedTurn || id !== current || context?.conversation === null)) return unmatchedFailure(state);
  if ((type === "turn_aborted" || hook?.hook_event_name === "Interrupt" || hook?.hook_event_name === "Stop") &&
    id && current && id !== current) return null;
  const stopped = !!(state?.program || state?.serverActive) && hook?.hook_event_name === "Stop" && !continuesFromReply(context?.reply);
  const reduction = codexQuestionStatus(stopped ? { ...state, stopped } : state, {
    record,
    hook,
    confirmed: !!id && (context?.conversation === undefined || session === context.conversation) &&
      (hook?.hook_event_name === "UserPromptSubmit" ||
        (hook?.hook_event_name === "PreModelRequest" && hook.kind === "sampling")),
    edge: readCodexStatus(payload, at, state, context),
    receivedAt: at,
  });
  // Recorded settings also say the mode codex runs in (mode.ts).
  const mode = record ? codexModeEdge(record, context?.conversation) : null;
  return mode ? { ...reduction, events: [...reduction.events, mode] } : reduction;
};

/** The displayed chat has the root record. Startup dialogs have independent
 * ids and can clear themselves while the chat is still running.
 *
 * The displayed chat can be a side chat (`/side`), and the record does not say
 * so. While the server has the main chat at work, an ending here is not its
 * own: the terminal only stops speaking for it. */
export const normalizeCodexProgram: NonNullable<AgentStatus["program"]>["normalize"] = (report, at, previous) => {
  if (report.id !== null) return null;
  const state = decoderState(previous);
  const program = state?.program;
  const fold = (edge: AgentStatusEvent | null, next?: DecoderState["program"], from = state) =>
    codexQuestionStatus({ ...from, program: next }, { edge, receivedAt: at });
  const running = state?.questions?.ended === false;
  // The terminal's own prompt is gone from the screen. A Plan question the
  // rollout still has open is not the terminal's to answer, and one the turn
  // runs on beside is said again by the fold.
  const promptGone: AgentStatusEvent = state?.questions?.calls.size
    ? { kind: "resumed", reason: "permission", at } : { kind: "resumed", at };
  const leaveTurn = (word: "done" | "error" | "side") => program
    ? fold(program === "blocked" ? promptGone : null, undefined, { ...state, leftOn: state?.leftOn ? "side" : word }) : null;
  switch (report.state) {
    case "working":
      if (program === "working") return null;
      if (program === "blocked") return fold({ kind: "resumed", at }, "working");
      // The prompt may have closed while an editor held the screen.
      if (running) return fold(promptGone, "working");
      return fold({ kind: "turn-observed", at }, "working");
    case "blocked": {
      const wait: AgentStatusEvent = { kind: "waiting", at, reason: report.reason === "question" ? "question" : "permission" };
      if (program || running) return fold(wait, "blocked");
      // Leaving a side chat goes from its "done" straight to the parent's
      // prompt. A wait only parks a running turn, so the turn is opened first.
      const opened = fold({ kind: "turn-observed", at }, "blocked");
      const waiting = fold(wait, "blocked", decoderState(opened.state));
      return { ...waiting, events: [...opened.events, ...waiting.events] };
    }
    case "done":
      return state?.serverActive ? leaveTurn("done") : fold({ kind: "turn-end", at });
    case "error":
      if (state?.serverActive) return leaveTurn("error");
      return fold(turnFailedEvent(at, "unknown", undefined));
    case "idle":
      // A chat resumed with a goal can be at rest: no turn was seen to run.
      if (state?.serverActive && running) return leaveTurn("side");
      // Esc returns directly to idle, and so does opening an empty side chat.
      // Without a server, a turn the hooks know waits for them to say which.
      // Acknowledging a result also emits idle, but must leave the result and
      // its notification intact.
      if (program && state?.stopped) return fold({ kind: "turn-end", at });
      if (program && namesRunningTurn(state?.asyncQuestions) && state?.serverActive === undefined) return leaveTurn("side");
      if (program) return fold({ kind: "interrupted", at });
      return state?.questions ? null : { kind: "ready", at };
    case "clear":
      // An external editor or suspension hands the terminal away. Leave
      // activity intact and let hooks settle it until the next report.
      return program ? fold(null) : null;
    default:
      return null;
  }
};
