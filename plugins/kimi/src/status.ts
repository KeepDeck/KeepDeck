import reporterManifest from "../resources/keepdeck-session-reporter/kimi.plugin.json";
import {
  additionalContextReply,
  asNonEmptyString,
  decodeStatusPayload,
  frameTeammateMail,
  reduceQuestionStatus,
  releasedSince,
  turnFailedEvent,
  unmatchedFailure,
  type AgentStatus,
  type AgentStatusEvent,
  type EventActor,
  type EventAttribution,
  type MailChannel,
  type MailReplyRenderer,
  type QuestionState,
  type StatusNormalizer,
  type StatusReduction,
} from "@keepdeck/plugin-api";
import { kimiRecords, mainRecordTime, type WireRecord } from "./tail";
import { kimiQuestionCall } from "./questions";

/**
 * Messages waiting for this pane, in the shape kimi's hooks accept.
 *
 * kimi does NOT speak claude's hook-output schema, and this file used to
 * assume it did — `decision`/`reason` on `Stop`, a root `additionalContext`
 * on `UserPromptSubmit`. Both were dropped in silence, so kimi never
 * received a single message through this channel; the only ones that landed
 * came through the terminal. Its parser reads two keys — `message` and
 * `hookSpecificOutput` — and lets anything else through unread.
 *
 * `UserPromptSubmit` takes a plain `message`: kimi appends every non-blocking
 * hook message to the turn the person just opened, wrapped in its own
 * `<hook_result>` element.
 *
 * `SessionStart` takes `additionalContext`, since kimi 2.9.0: it is before the
 * model from the session's first request, on a fresh launch, `/new` and a
 * resume alike, and kimi does not show it to the person.
 *
 * `Stop` is not a channel ([`KIMI_MAIL_CHANNELS`]). It could carry mail — a
 * block (`permissionDecision: "deny"`) makes kimi continue the turn with the
 * reason appended — but it fires for subagents with no agent identity, so a
 * message handed out there could land in a subagent and never reach the
 * agent it was written for.
 *
 * The framing is the point. `<teammate-message>` names whose words these
 * are and the sentence after it says how much authority they carry: another
 * agent's output, not the human's instruction. A terminal paste can say
 * neither, because it arrives as keystrokes indistinguishable from typing.
 *
 * The role comes framed by the host and goes first, alone when no mail waits.
 */
export const renderKimiMail: MailReplyRenderer = ({ event, messages, waiting, role, cliVersion }) => {
  const mail = frameTeammateMail(messages, waiting);
  const text = role ? [role, mail].filter(Boolean).join("\n") : mail;
  switch (event.hook_event_name) {
    case "UserPromptSubmit":
      return JSON.stringify({ message: text });
    case "SessionStart":
      // An older kimi drops this answer in silence, and the role and the
      // brief would be booked as delivered. Refused, both wait for the first
      // prompt.
      if (releasedSince(cliVersion, [2, 9, 0]) === false) return null;
      return additionalContextReply("SessionStart", text);
    default:
      // Not a channel: the deck never asks this renderer about any other
      // event.
      return null;
  }
};

/**
 * Where kimi's hooks ask for mail: exactly the events the companion
 * manifest arms with `--ask`, so the manifest is the one list. `Stop` is not
 * among them: it fires for subagents too, with no agent identity, so mail
 * handed out there could land in a subagent — a pane whose turn is running is
 * woken once it ends. None of kimi's channels runs at turn end.
 *
 * `SessionStart` runs outside any turn, so it takes standing context and
 * leaves work to the turn that acts on it.
 */
export const KIMI_MAIL_CHANNELS: readonly MailChannel[] = reporterManifest.hooks
  .filter((hook) => hook.command.split(" ").includes("--ask"))
  .map((hook) => ({ event: hook.event, atTurnEnd: false, outsideTurn: hook.event === "SessionStart" }));

/**
 * The conversation a hook can bring the role into: the two events whose
 * answer kimi adds to the main agent's context.
 *
 * `compacted` is never true here. Kimi starts no session after a compaction
 * and its prompt hook does not mention one; only the main wire records it
 * (`context.apply_compaction`, read in ./tail.ts).
 */
export function kimiRoleContext(event: Record<string, unknown>) {
  const name = event.hook_event_name;
  if (name !== "SessionStart" && name !== "UserPromptSubmit") return null;
  const conversation = asNonEmptyString(event.session_id);
  return conversation ? { conversation, compacted: false } : null;
}

/**
 * Whose report this is, in kimi's terms.
 *
 * - `UserPromptSubmit` runs only for prompts of origin `user` — never a
 *   subagent's — so it is the main agent's.
 * - `SessionStart` is a ROOT session's: a subagent reports `SubagentStart`
 *   instead, foreground or background (2.3.0 and 2.5.1, measured — see
 *   binding.ts).
 * - The permission pair carries `agent_id`, `"main"` for the main agent.
 * - `Stop`, `Interrupt` and `StopFailure` carry no agent identity and fire for
 *   subagents too: nobody can say whose they are, and the main wire reports
 *   the real endings, so they move nothing.
 * - A record of the main wire is the main agent's.
 */
export const attributeKimiEvent = (payload: unknown): EventAttribution | null => {
  const decoded = decodeStatusPayload(payload);
  if (!decoded) return null;
  if (decoded.source === "record") return { event: null, actor: "main", status: true };
  const event = asNonEmptyString(decoded.event.hook_event_name);
  if (!event) return null;
  let actor: EventActor = "unknown";
  if (!decoded.reduced) {
    if (event === "UserPromptSubmit" || event === "SessionStart") actor = "main";
    else if (event === "PermissionRequest" || event === "PermissionResult") {
      const agentId = asNonEmptyString(decoded.event.agent_id);
      actor = agentId === "main" ? "main" : agentId ? "child" : "unknown";
    }
  }
  const status = event === "UserPromptSubmit" ? actor !== "child" : actor === "main";
  return { event, actor, status };
};

/**
 * kimi's turn-lifecycle payloads → status edges. The reporter (a hook in
 * the user-installed companion plugin) wraps each payload verbatim under
 * `event`; base fields per kimi's hooks doc: `{hook_event_name, session_id,
 * cwd}`, snake_case.
 *
 * Stop, Interrupt and StopFailure can come from children. Main-agent
 * endings arrive through the wire or the terminal root.
 */
const readKimiStatus = (
  payload: unknown,
  at: number,
): AgentStatusEvent | null => {
  const decoded = decodeStatusPayload(payload);
  if (!decoded) return null;
  if (decoded.source === "record") return kimiRecords.read(decoded.record);
  const event = decoded.event;
  switch (event.hook_event_name) {
    case "SessionStart":
      // A conversation opened at the prompt, nothing running. Only
      // two sources reach a hook, and both fire while idle (2.5.1, measured;
      // task-618, task-619): `resume` for `--session`/`-c` at launch,
      // `/reload`, a session picked in `/sessions` and a fork; `startup` for
      // `/new`, `/clear`, and a fresh launch — whose session is made by its
      // first message, or by a command that needs one (`/title`), with the
      // first turn's start only after kimi has waited out this hook. A
      // command typed during a turn is queued as text, never run, and no
      // compaction, subagent or `/btw` fires one.
      return event.source === "startup" || event.source === "resume"
        ? { kind: "ready", at }
        : null;
    case "UserPromptSubmit":
      return { kind: "turn-start", at };
    case "Stop":
    case "Interrupt":
    case "StopFailure":
      return null;
    case "PermissionRequest":
      return { kind: "waiting", at, reason: "permission" };
    case "PermissionResult":
      return { kind: "resumed", at, reason: "permission" };
    default:
      return null;
  }
};

// A goal can end either inside a turn (the answer is still coming) or
// between turns (e.g. the runtime exhausted its budget after turn.ended).
type Goal = "active" | "between";
type Program = "working" | "blocked" | { readonly doneAt: number };

class KimiFacts {
  constructor(
    readonly questions?: QuestionState,
    readonly goal?: Goal,
    readonly program?: Program,
    readonly wirePromptAt?: number,
  ) {}
}

function goalActive(record: WireRecord): boolean | undefined {
  if (record.type === "goal.clear") return false;
  if (record.type !== "goal.create" && record.type !== "goal.update") return undefined;
  if (record.status === "active" || (record.type === "goal.create" && record.status === undefined)) return true;
  if (record.status === "paused" || record.status === "blocked" || record.status === "complete") return false;
  // Most updates only carry counters.
  return undefined;
}

function reduceKimi(
  before: KimiFacts | undefined,
  edge: AgentStatusEvent | null,
  program: Program | undefined,
  record?: WireRecord,
): StatusReduction {
  let goal = before?.goal;
  const at = record ? mainRecordTime(record) : null;
  let wirePromptAt = before?.wirePromptAt;
  if (edge?.kind === "turn-start" || edge?.kind === "ready" ||
      (!record && edge?.kind === "turn-observed" && before?.questions?.ended)) wirePromptAt = undefined;
  if (record && at !== null) {
    // Hooks and terminal records do not identify the main wire request.
    if (record.type === "turn.prompt" && at >= (wirePromptAt ?? -Infinity)) wirePromptAt = at;
    if (record.type === "turn.ended") {
      if (edge?.kind === "turn-failed" && (wirePromptAt === undefined || at < wirePromptAt)) {
        return unmatchedFailure(before);
      }
      if (wirePromptAt !== undefined && at >= wirePromptAt) wirePromptAt = undefined;
    }
    const active = goalActive(record);
    if (active === true) goal ??= "active";
    if (active === false) {
      if (goal === "between") edge = { kind: "turn-end", at };
      goal = undefined;
    }
    if (goal && record.type === "turn.prompt") goal = "active";
    if (goal && edge?.kind === "turn-end") {
      // Even continuation=none precedes a goal_continuation prompt.
      goal = "between";
      edge = null;
    }
    // OSC can finish the foreground before the first poll sees task.started.
    // Reapply that same result with the newly discovered task brackets in
    // place. The tracker holds it until the last task closes or a wake starts.
    if (edge?.kind === "turn-end" && record.continuation === "background" &&
      typeof program === "object" && at <= program.doneAt) {
      const { doneAt } = program;
      return {
        kind: "status-reduction",
        state: new KimiFacts(before?.questions, goal),
        events: [{ kind: "turn-observed", at: doneAt }, { kind: "turn-end", at: doneAt }],
      };
    }
  }
  const result = reduceQuestionStatus(before?.questions, edge, record && kimiQuestionCall(record));
  if (result.state !== before?.questions) {
    if (result.state?.ended && (edge?.kind === "interrupted" || edge?.kind === "turn-failed")) goal = undefined;
    if (record && result.state?.ended) program = undefined;
    if (!result.state?.ended && typeof program === "object") program = undefined;
  }
  const state = result.state === before?.questions && goal === before?.goal &&
    program === before?.program && wirePromptAt === before?.wirePromptAt
    ? before : new KimiFacts(result.state, goal, program, wirePromptAt);
  const reduction: StatusReduction = { kind: "status-reduction", state, events: result.events };
  if (record?.type !== "turn.prompt" || at === null) return reduction;
  return {
    ...reduction,
    confirmTurn(live) {
      const current = live instanceof KimiFacts ? live : undefined;
      if (current?.wirePromptAt !== undefined && current.wirePromptAt >= at) return live;
      return new KimiFacts(current?.questions, current?.goal, current?.program, at);
    },
  };
}

export const normalizeKimiStatus: StatusNormalizer = (payload, at, context) => {
  const decoded = decodeStatusPayload(payload);
  const record = decoded?.source === "record" ? decoded.record : undefined;
  const before = context?.state instanceof KimiFacts ? context.state : undefined;
  const session = decoded?.source === "hook" ? asNonEmptyString(decoded.event.session_id) : undefined;
  if (context?.conversation && session && session !== context.conversation) return null;
  let edge = readKimiStatus(payload, at);
  if (record?.type === "turn.prompt" && context?.conversation === null) return null;
  if (edge?.kind === "turn-start" && (before?.program === "working" || before?.program === "blocked")) edge = null;
  // One approval answered is not all of them: the root stays blocked while
  // any is open, and kimi does not report it again.
  if (edge?.kind === "resumed" && before?.program === "blocked") edge = null;
  return reduceKimi(before, edge, before?.program, record);
};

/** Kimi's root describes the foreground turn. Named subagents and detached
 * processes have separate lifetimes, tracked from the main wire. */
export const kimiProgram: NonNullable<AgentStatus["program"]> = {
  app: "kimi-code",
  normalize(report, at, previous) {
    if (report.id !== null) return null;
    const before = previous instanceof KimiFacts ? previous : undefined;
    const program = before?.program;
    switch (report.state) {
      case "working":
        if (program === "working") return null;
        // A prompt already opened this request. The terminal's receipt
        // time can follow its wire prompt and cannot move that boundary.
        if (program === undefined && before?.questions?.ended === false) {
          return reduceKimi(before, null, "working");
        }
        return reduceKimi(before, { kind: program === "blocked" ? "resumed" : "turn-observed", at }, "working");
      case "blocked": {
        const wait: AgentStatusEvent = { kind: "waiting", at, reason: report.reason === "question" ? "question" : "permission" };
        if (!before?.questions?.ended) return reduceKimi(before, wait, "blocked");
        const start = { kind: "turn-observed", at } as const;
        const result = reduceKimi(before, start, "blocked");
        return { ...result, events: [start, wait] };
      }
      case "done":
        if (before?.goal) return reduceKimi(before, null, undefined);
        return reduceKimi(before, { kind: "turn-end", at }, { doneAt: at });
      case "error":
        return reduceKimi(before, turnFailedEvent(at, "unknown", undefined), undefined);
      case "idle":
        if (program === "working" || program === "blocked") {
          return reduceKimi(before, { kind: "interrupted", at, scope: "main" }, undefined);
        }
        return before?.questions ? null : { kind: "ready", at };
      case "clear":
        return program ? reduceKimi(before, null, undefined) : null;
      default:
        return null;
    }
  },
};
