import {
  actorFromFields,
  asNonEmptyString,
  decodeStatusPayload,
  additionalContextReply,
  frameTeammateMail,
  isJsonRecord,
  turnFailedEvent,
  unmatchedFailure,
  type AgentPermissionMode,
  type AgentStatus,
  type AgentStatusEvent,
  type EventAttribution,
  type MailChannel,
  type MailReplyRenderer,
  type StatusNormalizer,
  type ProgramStatus,
  type StatusObservation,
  type StatusReceipt,
} from "@keepdeck/plugin-api";
import { claudeTail, readGoalCheck, type GoalCheck } from "./tail";

/**
 * The background-task kinds that WAKE the session when they finish, and so
 * hold the turn open.
 *
 * An ALLOWLIST, deliberately. claude's published schema names four kinds
 * (`shell`, `subagent`, `monitor`, `workflow`), but the mapper it actually
 * ships emits ten (decompiled from 2.1.220) — and most of the six it leaves
 * undocumented are not work this pane is waiting on:
 *
 *     local_agent → subagent          local_workflow → workflow
 *     monitor_mcp → monitor           monitor_project     → monitor
 *     mcp_task    → "MCP task"        local_bash     → shell
 *     in_process_teammate → teammate  remote_agent   → "cloud session"
 *     dream       → dream             auto_mode_scan → "auto-mode scan"
 *
 * What each exclusion costs, and why it is still right:
 *
 * - `shell` can be a server parked by the user or a background command
 *   that wakes the agent. The hook alone cannot tell. Waiting on every
 *   server would park every later turn. The terminal root can distinguish
 *   the two and stays working across a wake in Claude Code 2.1.347.
 * - `teammate` is worse, because an IDLE teammate looks identical to a busy
 *   one here: it keeps `status: "running"`, its idleness lives in an
 *   `isIdle` flag the payload does not carry, and the entry survives until
 *   the teammate is killed (claude only evicts TERMINAL tasks). Parking on
 *   it would hold every later turn open for the life of the team — the pane
 *   would never say "done" again. Teammate liveness needs a signal that
 *   brackets a teammate's TURN, not a list that outlives it.
 * - `cloud session` is a detached `--bg` run managed by `claude agents`; it
 *   does not wake this session (claude's own wording: "Detached — N tasks
 *   still running").
 * - `dream` and `auto-mode scan` are ambient housekeeping, not the turn.
 * - a bare `monitor` is a WebSocket monitor, which may watch a stream that
 *   never fires — see [`wakes`] for how it is told apart from the MCP one.
 *
 * An unknown KIND therefore does NOT hold the turn open. That inverts the
 * earlier bet, and the table above is why: of six kinds we had never seen,
 * exactly one was work that wakes the session. An unknown ENTRY SHAPE ends
 * the turn for the same reason a bad list does — ending is the recoverable
 * mistake ([`outlivesTurn`]).
 *
 * The OTHER half of this decision lives in the host's status fold, which
 * holds a turn open while an agent-turn bracket is unclosed. The two are a
 * disjunction over different kinds — this list covers what has no bracket
 * (a workflow, an MCP monitor, a subagent still queued), the fold covers
 * what the list cannot judge (teammates) — and their defaults differ on
 * purpose. Read `reduceStatus` in src/domain/status/activity.ts before
 * changing either.
 */
const SELF_WAKING = new Set(["subagent", "workflow", "monitor", "MCP task"]);

/**
 * Whether ONE in-flight entry will wake the session when it finishes.
 *
 * `monitor` needs more than its name. The wire collapses claude's two
 * monitor kinds into that one string, and for this question they are
 * opposites: an MCP monitor is a tool call that will return, while a
 * WebSocket monitor can watch a stream that never fires — and parking on
 * one that never fires is the unrecoverable failure the whole allowlist
 * exists to avoid. They ARE separable: the mapper attaches `server`/`tool`
 * to the MCP kind and nothing at all to the WebSocket kind (decompiled from
 * 2.1.220), so a monitor that names its server is the one worth waiting for.
 */
function wakes(task: Record<string, unknown>): boolean {
  if (typeof task.type !== "string" || !SELF_WAKING.has(task.type)) {
    return false;
  }
  if (task.type !== "monitor") return true;
  // NAMES its server — an empty string names nothing, and reading it as a
  // name would park on exactly the monitor this check exists to exclude.
  return typeof task.server === "string" && task.server !== "";
}

/**
 * Whether a turn-ending payload reports work that OUTLIVES the turn.
 *
 * `Stop` fires when the MAIN thread finishes its reply — a thread that may
 * have launched background agents still running behind it, and that claude
 * will wake again once they finish. `background_tasks` is the discriminator
 * claude ships for exactly this question (its own schema: "distinguish
 * 'session is done' from 'session is paused waiting for background work to
 * wake it'"), and it lists ONLY in-flight work — so an entry's `status` is
 * claude's business rather than ours (binary-probed on 2.1.220: a task that
 * finished before `Stop` leaves `[]`, one still running is listed).
 *
 * Its TYPE, though, is ours to read: not everything in flight will wake the
 * session — see [`SELF_WAKING`].
 *
 * Anything that is not an array — the field absent on an older build, a
 * shape a newer one invents — reads as "no background work". So does a
 * payload too big to forward whole, which arrives as its event name alone.
 * Ending the turn is the RECOVERABLE mistake in every one of those cases:
 * the next prompt opens a new turn, while a turn wrongly held open strands
 * the pane on "Working" until the process dies.
 */
function outlivesTurn(event: Record<string, unknown>): boolean {
  const tasks = event.background_tasks;
  if (!Array.isArray(tasks)) return false;
  return tasks.some((task) => isJsonRecord(task) && wakes(task));
}

/** The two 400s claude raises when the request no longer FITS — the wording
 * of its own detector, verbatim (decompiled from 2.1.222, where the same
 * pair triggers the reactive compaction). */
const CONTEXT_OVERFLOW =
  /prompt is too long|input is too long for requested model/;

/**
 * Whether a turn-failure payload reports a context OVERFLOW — the session
 * outgrowing its window, which is not a failure at all.
 *
 * Running out of context is ordinary operation of a long session, and
 * claude's own answer to it is to compact and retry the SAME request:
 * measured live on 2.1.226 (transcript `compact_boundary`, `trigger: "auto"`,
 * 1000080 tokens in, 18023 out, the session working straight on afterwards)
 * while KeepDeck was carding the pane red and announcing "Invalid request".
 * Neither the red nor the notification survives that: the turn did not end,
 * so nothing about the turn may be reported. What the edge still owes the
 * host is the bracket release — see the case site.
 *
 * NARROW ON PURPOSE, in both directions:
 *
 * - `invalid_request` also covers a genuinely malformed request, which is a
 *   real failure and must still card, so the reason alone cannot decide it.
 * - a payload whose `error_details` is absent or not a string is NOT
 *   recognised and fails the turn as before — the reporter reduces an
 *   oversize payload to its event name, and swallowing a failure we could
 *   not READ would hide the very errors this lane exists to surface.
 *
 * THE COST, stated plainly: claude does give up when compaction is
 * impossible or its rapid-refill breaker trips, and there the turn really
 * does end here — reporting no ending leaves the pane on "Working" until the
 * user's next prompt. Accepted: that mistake is silent, where the one it
 * replaces told the user something had broken that had not.
 */
function contextOverflowed(event: Record<string, unknown>): boolean {
  return (
    event.error === "invalid_request" &&
    typeof event.error_details === "string" &&
    CONTEXT_OVERFLOW.test(event.error_details)
  );
}

/**
 * claude's turn-lifecycle payloads → status edges. The reporter wraps each
 * hook payload verbatim under `event`; the fields here are pinned by the
 * Claude Code hook schemas and the Mod events below.
 *
 * - `UserPromptSubmit` → the turn is running.
 * - `Interrupt` → a cancelled main turn. Esc inside a goal check may only
 *   reach the Mod or leave evidence in the transcript.
 * - `Stop` → background snapshot. Any Stop hook can continue the turn.
 *   The Mod's main answer or the transcript confirms the last snapshot.
 * - `StopFailure` → the turn died on an API error; `error` is claude's
 *   typed reason (`rate_limit`, `authentication_failed`, …), verified to
 *   ride in the payload — no per-matcher fan-out needed. Background work is
 *   deliberately NOT consulted here: a turn that died needs the user now,
 *   and surviving background tasks do not make it un-failed. The ONE
 *   exception is a context overflow, which is not a death at all —
 *   [`contextOverflowed`].
 * - `Notification` → waiting, but only the two types that mean "parked on
 *   the user": `permission_prompt` and `agent_needs_input`. Binary-verified
 *   caveat (2.1.220): these are 6-second IDLE NUDGES, not dialog-open
 *   events — while the user keeps typing they may never fire, and even
 *   idle they run ≥6s late. The waiting edge is therefore best-effort for
 *   claude; a confirmed ending still settles the turn. `idle_prompt` and
 *   the rest are not turn states — dropped.
 * - `SubagentStart`/`SubagentStop` → the open/close bracket of ONE agent
 *   turn running beside the main thread. Both a background subagent and a
 *   teammate raise them, and the pair carries the same `agent_id`.
 * - `PostToolUse`/`PostToolUseFailure` → resumed. claude has no approval-REPLY hook, but an
 *   approved tool RUNS — its completion is the first post-approval hook
 *   and proves the wait resolved. That makes it a BACKSTOP rather than the
 *   resolution: for a long-running tool it lands only when the tool
 *   finishes, which for the commands people stop to approve is minutes.
 *   The host closes that window itself, from the user's own keystroke —
 *   this hook settles a pane whose answer never came through it. Mid-turn
 *   repeats are absorbed by the reducer without an emit, so per-tool
 *   volume costs nothing downstream. Subagent tool calls arrive here too
 *   — see the case for why they are NOT filtered.
 *
 * - `SessionStart` → a context rebuild, and ONLY for `source: "compact"`.
 *   The other four sources describe a session sitting at its prompt.
 */
export const MOD_COMPLETE_EVENT = "KeepDeckTurnComplete";
export const MOD_INTERRUPT_EVENT = "KeepDeckInterrupt";
export const MOD_PROMPT_ACCEPTED_EVENT = "KeepDeckPromptAccepted";

/** Decode one Stop and its later confirmation together. Keep only the
 * disposition of the latest task list, never the hook body or assistant text.
 * The host owns the checkpoint per pane and can replay a preview after mail. */
type Background = "wake" | "empty" | "other";
type Stop = { kind: "stop"; at: number; background: Background };
type Answer = Extract<AgentStatusEvent, { kind: "turn-end" }>;
type Boundary = Stop | Answer;
type Outcome = Answer | Extract<AgentStatusEvent, { kind: "parked" }>;
type Program = {
  phase: "working" | "blocked" | "settled";
  at: number;
  record: ProgramStatus;
  confirmed?: Outcome;
  /** Main prompt confirmed since this root was last reported. */
  answeredPrompt?: string;
};
// A submitted prompt can precede its first terminal report. In that window
// only a reminder naming this prompt can take over from a previous root.
// A withdrawn active root leaves its turn open until a result or a new turn.
// Both withdrawn and a fresh pane admit hook reminders.
type WaitSource = "osc" | "awaiting-root" | "withdrawn";

/** Opaque to the tracker. Hook prompt ids belong to a separate namespace
 * from the turn ids the Mod pairs inside Claude. */
class TurnFacts {
  constructor(
    readonly promptId?: string | null,
    readonly boundary?: Boundary,
    readonly goal?: GoalCheck,
    readonly program?: Program,
    readonly waitSource?: WaitSource,
  ) {}
}

const pastLaunch: StatusReceipt = { state: "closed" };

function atLaunch(observation?: StatusObservation) {
  return observation?.generation === 0 && observation.checkpoint !== pastLaunch.state ? observation : undefined;
}

function mainSessionStarted(launch: StatusObservation, source: unknown): { receipt?: StatusReceipt; retract?: ProgramStatus } {
  if (launch.checkpoint === undefined) return { receipt: pastLaunch };
  const dialog = launch.program;
  if (!dialog) return {};
  switch (source) {
    case "resume": return { receipt: { state: "resume", confirmByProgram: dialog } };
    case "startup": return launch.checkpoint === "startup" ? { receipt: pastLaunch, retract: dialog } : {};
    case "clear": case "fork": return { receipt: pastLaunch };
    default: return {};
  }
}

function programUnavailable(previous: unknown) {
  if (!(previous instanceof TurnFacts) || (previous.waitSource !== "osc" && previous.waitSource !== "awaiting-root")) return null;
  const program = previous.program;
  const outcome = program?.confirmed;
  const source = program && program.phase !== "settled" && !outcome ? "withdrawn" : undefined;
  return {
    kind: "status-reduction" as const,
    state: new TurnFacts(previous.promptId, previous.boundary, previous.goal, undefined, source),
    events: outcome?.kind === "turn-end" ? [outcome] : [],
  };
}

/** Claude keeps the root working across goal evaluations and background
 * wakes. A named record can disappear while the root is still busy. */
export const claudeProgram: NonNullable<AgentStatus["program"]> = {
  app: "claude-code",
  unavailable: (_at, previous) => programUnavailable(previous),
  normalize(report, at, previous, observation) {
    if (report.id !== null) return null;
    const before = previous instanceof TurnFacts ? previous : undefined;
    const program = before?.program;
    const active = program && program.phase !== "settled";
    const activity = observation?.activity;
    const followsResult = program?.phase === "settled" || activity === "done" || activity === "failed";
    let receipt: StatusReceipt | undefined;
    let retract: ProgramStatus | undefined;
    const update = (phase: Program["phase"] | undefined, ...events: AgentStatusEvent[]) => {
      const ended = phase === "settled";
      const fresh = followsResult && (phase === "working" || phase === "blocked");
      const state = new TurnFacts(fresh ? undefined : before?.promptId, ended || fresh ? undefined : before?.boundary,
        ended || fresh ? undefined : before?.goal, phase && { phase, at, record: report }, "osc");
      return { kind: "status-reduction" as const, state, events, receipt, retract };
    };
    const launch = atLaunch(observation);
    if (launch) {
      if (report.state === "idle" && (launch.checkpoint === undefined || launch.program)) {
        // No turn ran behind a launch dialog. The terminal can confirm
        // its prompt by itself, including on installations without hooks.
        receipt = pastLaunch;
        retract = launch.program;
        return update(undefined, { kind: "ready", at });
      }
      if (report.state === "blocked" && report.reason === "permission") {
        receipt = { state: launch.checkpoint ?? "startup", confirmByProgram: report };
      } else if (report.state !== "clear") receipt = pastLaunch;
    }
    switch (report.state) {
      case "working":
        if (program?.phase === "working") {
          // Keep the latest root identity for withdrawal and for ordering
          // against a confirmed answer, without restarting the activity clock.
          const current = { ...program, record: report, answeredPrompt: undefined };
          const state = new TurnFacts(before?.promptId, before?.boundary, before?.goal, current, "osc");
          return { kind: "status-reduction", state, events: [] };
        }
        return update("working", { kind: active || activity === "waiting" ? "resumed" : "turn-observed", at });
      case "blocked": {
        const wait: AgentStatusEvent = { kind: "waiting", at, reason: report.reason === "question" ? "question" : "permission" };
        // A dialog can be the first report after a completed turn.
        return followsResult
          ? update("blocked", { kind: "turn-observed", at }, wait)
          : update("blocked", wait);
      }
      case "done":
        // This is a result even when neither hooks nor the Mod is present.
        // An empty task list also releases orphaned subagent brackets.
        return update("settled", (program?.confirmed?.kind === "turn-end" && program.confirmed.liveAgentIds?.length === 0) ||
          (before?.boundary?.kind === "stop" && before.boundary.background === "empty")
          ? confirmedStop("empty", at) : { kind: "turn-end", at });
      case "error":
        return update("settled", turnFailedEvent(at, "unknown", undefined));
      case "idle":
        if (active || (!followsResult && (activity === "waiting" ||
          (activity === "working" && before?.waitSource === "withdrawn")))) {
          return update("settled", { kind: "interrupted", at, scope: "main" });
        }
        if (!program && activity === "working") {
          // A startup idle can trail the hook that opened the first turn.
          // It reports no work for that prompt. Keep a matching reminder eligible.
          if (before?.waitSource === "awaiting-root") return null;
          const state = new TurnFacts(before?.promptId, before?.boundary, before?.goal, undefined, "awaiting-root");
          return { kind: "status-reduction", state, events: [], receipt };
        }
        if (before?.waitSource === "osc") return null;
        return before || followsResult
          ? update(undefined) : update(undefined, { kind: "ready", at });
      case "clear":
        // A clear proves nothing by itself. Fall back to a result already
        // confirmed by Stop and the Mod or transcript, if we have one.
        return programUnavailable(before);
      default:
        return null;
    }
  },
};

function confirmedStop(background: Background, at: number): AgentStatusEvent {
  if (background === "wake") return { kind: "parked", at };
  // Only an authoritative empty list retires orphaned subagent brackets.
  return background === "empty" ? { kind: "turn-end", at, liveAgentIds: [] } : { kind: "turn-end", at };
}

/** Either half can arrive first while an asynchronous mail reply settles.
 * Use the most recent Stop, and consume a matching pair once. */
function joinBoundary(previous: Boundary | undefined, fact: Boundary): {
  boundary?: Boundary;
  edge: AgentStatusEvent | null;
} {
  const stop = fact.kind === "stop" ? fact : previous;
  const answer = fact.kind === "turn-end" ? fact : previous;
  if (stop?.kind === "stop" && answer?.kind === "turn-end" && stop.at <= answer.at) {
    return { edge: confirmedStop(stop.background, answer.at) };
  }
  if (previous && fact.at < previous.at) return { boundary: previous, edge: null };
  // Clear a stale approval for mail handover without restarting the clock.
  // A background agent may still be asking, so leave its wait alone.
  const resume = fact.kind === "stop" && fact.background !== "wake";
  return { boundary: fact, edge: resume ? { kind: "resumed", at: fact.at } : null };
}

export const normalizeClaudeStatus: StatusNormalizer = (payload, at, context) => {
  const decoded = decodeStatusPayload(payload);
  if (!decoded) return null;
  const before = context?.state instanceof TurnFacts ? context.state : undefined;
  let promptId = before?.promptId;
  let program = before?.program;
  let waitSource = before?.waitSource;
  let dismiss: ProgramStatus | undefined;
  let goal = before?.goal;
  let boundary = before?.boundary;
  let fact: Stop | AgentStatusEvent | null;
  if (decoded.source === "record") {
    const check = readGoalCheck(decoded.record, goal, boundary?.kind === "stop" ? boundary.at : undefined);
    if (check && "interruptedAt" in check) {
      fact = { kind: "interrupted", at: check.interruptedAt, scope: "main" };
    } else {
      goal = check;
      fact = claudeTail.read(decoded.record);
    }
  } else {
    const event = decoded.event;
    const name = event.hook_event_name;
    const session = asNonEmptyString(event.session_id);
    const id = asNonEmptyString(event.prompt_id);
    const foreign = context?.conversation && session && session !== context.conversation;
    if (name === "StopFailure") {
      if (event.agent_id) return null;
      if ((id && id !== promptId) || (context?.conversation !== undefined &&
        (!session || session !== context.conversation || promptId === undefined ||
          (promptId !== null && id !== promptId) || decoded.reduced))) {
        return unmatchedFailure(before);
      }
    }
    if (foreign) return null;
    if (name === "UserPromptSubmit") {
      if (event.agent_id) return null;
      // Null records an unnumbered main prompt. Undefined means none seen.
      promptId = context?.conversation === undefined ? id ?? undefined
        : session && session === context.conversation ? id ?? null : undefined;
      // A new main prompt after a confirmed answer can retire an apparently
      // active root. A root received since that answer may already be the new turn.
      const stale = program?.answeredPrompt && promptId && promptId !== program.answeredPrompt;
      if (waitSource === "osc" && (!program || program.phase === "settled" || stale)) {
        dismiss = program?.record;
        program = undefined;
        waitSource = "awaiting-root";
      }
    }
    if ((name === "Stop" || name === "Interrupt") && (event.agent_id || (id && promptId && id !== promptId))) return null;
    fact = hookFact(event, at);
    if (name === "Notification" && fact?.kind === "waiting") {
      if (waitSource === "osc" || (id && promptId && id !== promptId) ||
        (waitSource === "awaiting-root" && (!id || id !== promptId || event.agent_id))) fact = null;
      else if (waitSource === "awaiting-root") waitSource = undefined;
    }
  }

  let receipt: StatusReceipt | undefined;
  let retract: ProgramStatus | undefined;
  const launch = atLaunch(context?.observation);
  if (launch) {
    if (decoded.source === "hook" && fact?.kind === "ready") {
      // An incomplete SessionStart can precede the real one. Only the main
      // reporter with a session id can settle or restrict the pending dialog.
      if (attributeClaudeEvent(payload)?.actor === "main") {
        ({ receipt, retract } = mainSessionStarted(launch, decoded.event.source));
        if (retract) program = undefined;
      }
    } else if (fact || (decoded.source === "hook" && decoded.event.hook_event_name === "PostToolBatch")) {
      // A prompt is evidence even when its activity is suppressed. Record
      // it on receipt, before a pending mail reply can be overtaken.
      receipt = pastLaunch;
    }
  }

  let edge: AgentStatusEvent | null;
  if (fact?.kind === "stop" || fact?.kind === "turn-end") {
    ({ boundary, edge } = joinBoundary(boundary, fact));
    if (!boundary || (goal && fact.kind === "turn-end" && fact.at >= goal.at)) goal = undefined;
    if (!boundary && waitSource === "withdrawn") waitSource = undefined;
  } else {
    edge = fact;
    if (edge?.kind === "ready") promptId = undefined;
    if (edge && (!boundary || edge.at >= boundary.at) &&
      (edge.kind === "turn-start" || edge.kind === "turn-observed" ||
       edge.kind === "ready" || edge.kind === "interrupted" || edge.kind === "turn-failed")) {
      // The goal sentinel can precede its own UserPromptSubmit.
      if (edge.kind !== "turn-start" || boundary) goal = undefined;
      boundary = undefined;
      if (waitSource === "withdrawn") waitSource = undefined;
    }
  }

  if (program?.confirmed && fact && fact.at >= program.confirmed.at &&
    (fact.kind === "turn-start" || fact.kind === "turn-observed" || fact.kind === "stop")) {
    program = { ...program, confirmed: undefined };
  }
  if (program && program.phase !== "settled" && edge) {
    // Prompt hooks can arrive after the terminal already opened this turn.
    // A tool completion cannot answer a dialog the root still shows.
    if (edge.kind === "turn-start" || edge.kind === "turn-observed" ||
      (program.phase === "blocked" && edge.kind === "resumed")) edge = null;
    else if (edge.kind === "turn-end" || edge.kind === "parked") {
      // The foreground answer can be complete while the session is still
      // waiting for Bash. Keep its confirmation for fallback on PTY clear.
      if (edge.at >= program.at) {
        program = { ...program, confirmed: edge, answeredPrompt: edge.kind === "turn-end" ? promptId ?? undefined : undefined };
      }
      if (edge.kind === "turn-end") edge = null;
    } else if (edge.kind === "turn-failed" || edge.kind === "interrupted") {
      if (edge.at < program.at) edge = null;
      else program = { phase: "settled", at: edge.at, record: program.record };
    }
  }
  const mode = modeEdge(payload, at);
  const changed = promptId !== before?.promptId || boundary !== before?.boundary || goal !== before?.goal ||
    program !== before?.program || waitSource !== before?.waitSource;
  if (!mode && !changed && !receipt) return edge;
  const state = changed ? new TurnFacts(promptId, boundary, goal, program, waitSource) : before;
  const events = edge ? [edge] : [];
  if (mode) events.push(mode);
  return { kind: "status-reduction", state, events, receipt, retract, dismiss };
};

/**
 * claude's own name for the mode it runs in → the host's. `permission_mode`
 * rides on claude's hook input (UserPromptSubmit, Stop, PostToolUse, …; not
 * SessionStart) and is the EFFECTIVE mode — a `--dangerously-skip-permissions`
 * that settings disabled arrives as "auto" or "default", never as bypass
 * (probe-verified on 2.1.316, task-577). A name this dialect does not know
 * says nothing.
 */
export function claudePermissionMode(name: unknown): AgentPermissionMode | null {
  switch (name) {
    case "bypassPermissions":
      return "yolo";
    // `dontAsk` never asks either: what is not allowed already is refused
    // rather than put to the user. Not YOLO — it refuses — but no prompt
    // ever comes, so it is not `ask`.
    case "auto":
    case "dontAsk":
      return "auto";
    // `manual` is claude's accepted alias for `default`.
    case "default":
    case "manual":
    case "acceptEdits":
    case "plan":
      return "ask";
    default:
      return null;
  }
}

/** The mode a MAIN-agent hook says claude runs in. A subagent's hook carries
 * its own mode, which is not the pane's. */
function modeEdge(payload: unknown, at: number): AgentStatusEvent | null {
  const decoded = decodeStatusPayload(payload);
  if (decoded?.source !== "hook" || attributeClaudeEvent(payload)?.actor !== "main") return null;
  const mode = claudePermissionMode(decoded.event.permission_mode);
  return mode ? { kind: "permission-mode", at, mode } : null;
}

function hookFact(event: Record<string, unknown>, at: number): Stop | AgentStatusEvent | null {
  switch (event.hook_event_name) {
    case "Stop": {
      const empty = Array.isArray(event.background_tasks) && event.background_tasks.length === 0;
      return { kind: "stop", at, background: outlivesTurn(event) ? "wake" : empty ? "empty" : "other" };
    }
    case MOD_COMPLETE_EVENT:
      return { kind: "turn-end", at };
    case "Interrupt":
    case MOD_INTERRUPT_EVENT:
      return { kind: "interrupted", at, scope: "main" };
    case MOD_PROMPT_ACCEPTED_EVENT:
      return { kind: "turn-observed", at };
    case "UserPromptSubmit":
      return { kind: "turn-start", at };
    case "SubagentStart":
      // One agent loop serves both kinds of side work: a background subagent
      // and a teammate run through the same entry, which fires this on the
      // way in and `SubagentStop` on the way out, carrying the same
      // `agent_id` (probe-verified for subagents on 2.1.220; the teammate
      // path is the same function, decompiled). The bracket is what tells a
      // busy teammate from an idle one, which the task list cannot: it
      // reports both as `running` — see [`SELF_WAKING`]. claude does ship a
      // `TeammateIdle` hook, but it announces only the IDLE half and has no
      // counterpart for a teammate going busy, so it cannot bracket a turn
      // on its own.
      //
      // No id, no bracket: one that cannot be paired would never close, and
      // an open bracket holds the turn open. Dropping it risks ending a turn
      // early instead, which the next wake repairs.
      return typeof event.agent_id === "string" && event.agent_id
        ? { kind: "agent-turn-start", at, id: event.agent_id }
        : null;
    case "SubagentStop":
      // The id goes missing when the payload was too big to forward whole
      // (`last_assistant_message` rides on this one, so it is the newly
      // armed event that can realistically exceed the cap). The close still
      // has to land, and an end that cannot name what it closed is a
      // different fact with its own edge — one that discards every bracket
      // rather than silently taking the rest down with it under the guise
      // of a normal close.
      return typeof event.agent_id === "string" && event.agent_id
        ? { kind: "agent-turn-end", at, id: event.agent_id }
        : { kind: "agent-turns-cleared", at };
    case "PostToolUse":
    // A tool that was approved and then FAILED resolves the wait just as
    // one that succeeded does — claude routes those to a separate event,
    // and arming only the happy path left an answered approval amber until
    // the turn ended.
    case "PostToolUseFailure":
      // KNOWN IMPRECISION, deliberately kept. A subagent's own tool calls
      // reach this hook too (they carry `agent_id`), so with several agents
      // in flight one agent's completion can clear a wait another raised.
      // Gating on `agent_id` was tried and is WORSE: a wait is not tagged
      // with who raised it — claude's `Notification` carries no agent id —
      // so dropping subagent edges also drops the one that genuinely
      // resolved the wait, and a synchronous Task blocks the main thread
      // from sending any, leaving an answered approval amber for the whole
      // subagent run. Clearing early self-corrects (the next idle nudge
      // re-raises it); a stuck amber does not. Recoverable wins, the same
      // rule [`outlivesTurn`] follows. A real fix needs the wait to carry
      // its raiser, which needs data claude does not yet give us.
      return { kind: "resumed", at };
    case "StopFailure":
      // The session outgrew its window: claude compacts and retries the same
      // request, so the turn is still running — see [`contextOverflowed`].
      //
      // Reporting NOTHING would be wrong all the same, because `turn-failed`
      // carried a second fact this edge still owes: it released the host's
      // open agent-turn brackets. In the terminal case an agent turn opened
      // under a main thread that then died has nothing left that could ever
      // close it, and one open bracket holds back EVERY later ending — so the
      // pane would sit on "Working" with no bound at all, which is the one
      // unrecoverable failure the host's bracket set exists to prevent.
      // `agent-turns-cleared` is that half alone: it releases the brackets and
      // ends nothing, and at a pane holding none it folds to an identity, so
      // the ordinary overflow still reports nothing at all.
      //
      // The reverse cost is small and covered twice over: on the recovery
      // path a released bracket belonged to an agent that IS still running,
      // but claude lists it on the turn's own `Stop`, which [`outlivesTurn`]
      // then reads as parked rather than an ending.
      if (contextOverflowed(event)) return { kind: "agent-turns-cleared", at };
      return turnFailedEvent(at, event.error, event.error_details);
    case "SessionStart":
      // `source` is a CLOSED enum — `startup`, `resume`, `clear`, `compact`,
      // `fork` (read out of 2.1.222's own hook schema) — and it splits two
      // ways.
      //
      // A compaction rebuilds the context a recorded failure was about,
      // which retires it — the readable oversize request that motivated
      // this edge no longer cards at all, so what it now retires is the one
      // too damaged to recognise, and any other failure the user answers by
      // compacting. This event is the ONLY report a manual `/compact`
      // produces. It is a local command, so it runs through no turn: no
      // `UserPromptSubmit` before it and no `Stop` after (both
      // probe-verified on 2.1.222). The automatic compaction reports it
      // too, from inside a live turn, where the host's fold leaves the turn
      // untouched — which is why a compaction is never `ready`.
      //
      // The other four open a conversation at the prompt with nothing
      // running — a launch, a resume, `/clear`, a fork — and say so before
      // any turn: never at the first prompt (measured on 2.1.318: one
      // SessionStart at boot, none with the first UserPromptSubmit). That is
      // `ready`, which the host never cards — the reason these
      // four used to mint nothing. A folder claude does not trust yet holds
      // the event until the user answers its dialog, and the pane reads
      // "Started" until then, which is what it is.
      switch (event.source) {
        case "compact":
          return { kind: "context-compacted", at };
        case "startup":
        case "resume":
        case "clear":
        case "fork":
          return { kind: "ready", at };
        default:
          // A source the enum grows past us, or one a reporter could not
          // fill: no claim either way.
          return null;
      }
    case "Notification":
      switch (event.notification_type) {
        case "permission_prompt":
          return { kind: "waiting", at, reason: "permission" };
        case "agent_needs_input":
          return { kind: "waiting", at, reason: "question" };
        default:
          return null;
      }
    default:
      return null;
  }
}

/**
 * Messages waiting for this pane, in the shape claude's hooks accept.
 *
 * Four events can carry mail and no others. `Stop` hands the text over while
 * keeping the agent running, so a teammate's answer arrives without anyone
 * paying for a fresh wake. `UserPromptSubmit` appends to the turn the user
 * just opened, which is where mail that arrived while the pane was idle
 * belongs. `SessionStart` spares a starting pane the terminal entirely.
 *
 * `PostToolBatch` is the one that arrives WHILE THE AGENT IS WORKING, and it
 * is why a person can now correct a running agent through mail instead of
 * typing over their own half-written message. claude's own description of
 * it: fired once after every tool call in a batch has resolved, BEFORE THE
 * NEXT MODEL REQUEST — so the words are in front of the model on that very
 * request.
 *
 * ONE ENVELOPE FOR ALL FOUR: `hookSpecificOutput.additionalContext` under
 * the event's own name. claude calls it "non-error feedback delivered to the
 * model; the conversation continues so the model can act on it", and that
 * sentence is the whole of what this channel wants. The alternative —
 * `{decision:"block", reason}` — is not a second way to say the same thing.
 * It means something DIFFERENT on each event, and both meanings cost us:
 * blocked, `PostToolBatch` stops the agentic loop instead of feeding it,
 * and blocked, `Stop` files a teammate's words as a hook ERROR. Each shipped
 * once. Neither failed loudly. See the two cases below.
 *
 * The framing is the entire point of this channel. `<teammate-message>`
 * says whose words these are, and the sentence after it says what that
 * means — another agent's output, to be weighed, not an instruction from
 * the human, and one that cannot widen what the reader may do. A terminal
 * paste can promise none of that, which is the whole reason mid-turn
 * delivery goes here and never through the keyboard.
 */
/**
 * The events armed to ASK, declared beside the renderer that has to answer
 * them, and the one list both the arming and the deck read.
 *
 * The two must agree, and nothing else would notice them disagreeing. Armed
 * but not rendered: the hook waits out its whole window on every fire and
 * the messages are taken and put back for nothing. Rendered but not armed:
 * dead code, and that event's mail falls back to a paid terminal nudge.
 * Both are silent. `PostToolBatch` is what reaches a RUNNING turn: it fires
 * between the tool results and the next model request.
 *
 * `SessionStart` fires outside any turn: at startup, on a resume or a clear,
 * and on a compaction — which since 2.1.316 also runs on its own while the
 * session sits idle, before its prompt cache expires. A task handed over
 * there sat in a context no turn read (task-589), so it takes standing
 * context only, and work only when a turn is running through a compaction.
 */
export const CLAUDE_MAIL_CHANNELS: readonly MailChannel[] = [
  { event: "SessionStart", atTurnEnd: false, outsideTurn: true },
  { event: "UserPromptSubmit", atTurnEnd: false },
  { event: "PostToolBatch", atTurnEnd: false },
  { event: "Stop", atTurnEnd: true },
];

/**
 * Whose report this is. A subagent's hook carries `agent_id`; the main
 * agent's carries none, so a hook with the session's own fields and no
 * agent id is the main agent's. Every claude report may move the pane: the
 * normalizer already reads a subagent's events for what they are (agent-turn
 * brackets, and a tool use that clears an approval wait nobody can tag with
 * its raiser — `Notification` carries no agent id).
 */
export const attributeClaudeEvent = (payload: unknown): EventAttribution | null => {
  const decoded = decodeStatusPayload(payload);
  if (!decoded) return null;
  if (decoded.source === "record") return { event: null, actor: "main", status: true };
  const event = asNonEmptyString(decoded.event.hook_event_name);
  if (!event) return null;
  // The Mod states only the main agent's facts — it filters on claude's own
  // agent id before it speaks — and carries no session fields to read that
  // from here.
  if (event === MOD_COMPLETE_EVENT || event === MOD_INTERRUPT_EVENT || event === MOD_PROMPT_ACCEPTED_EVENT) {
    return { event, actor: "main", status: true };
  }
  const actor = actorFromFields(decoded.event, decoded.reduced, CLAUDE_HOOK_ACTOR_FIELDS);
  return { event, actor, status: true };
};

/** Where claude's hook payloads name who raised them: a subagent's carries
 * `agent_id`, every hook the session's `session_id`. */
const CLAUDE_HOOK_ACTOR_FIELDS = { childId: "agent_id", sessionId: "session_id" } as const;

const HOOK_CONTEXT_LIMIT = 10_000;

/** Never extend a turn merely to repeat a role. Stop remains a mail channel. */
function carriesRole(name: unknown) {
  return name === "SessionStart" || name === "UserPromptSubmit" || name === "PostToolBatch";
}

export function claudeRoleContext(event: Record<string, unknown>) {
  const name = event.hook_event_name;
  if (!carriesRole(name)) return null;
  const conversation = asNonEmptyString(event.session_id);
  return conversation ? { conversation, compacted: name === "SessionStart" && event.source === "compact" } : null;
}

export const renderClaudeMail: MailReplyRenderer = ({ event, messages, waiting, role }) => {
  const mail = frameTeammateMail(messages, waiting);
  let text = role ? [role, mail].filter(Boolean).join("\n") : mail;
  if (role && text.length > HOOK_CONTEXT_LIMIT) {
    // Let the host retry with just the role, keeping mail for the next hook.
    if (messages.length || !carriesRole(event.hook_event_name)) return null;
    if (role.length > HOOK_CONTEXT_LIMIT) {
      // Claude saves the whole field but shows only the first 2,000 UTF-16
      // units and a path. Put recovery instructions inside that preview.
      const read = "If you see only a preview, read the entire output file linked by this hook before acting on the KeepDeck role. If you cannot read it in full, pause and tell the user.";
      return JSON.stringify({
        systemMessage: "The KeepDeck role exceeds Claude's hook limit. Claude may need permission to read the full instructions.",
        hookSpecificOutput: { hookEventName: event.hook_event_name, additionalContext: `${read}\n${role}` },
      });
    }
    // The optional count of waiting letters would spill the role.
    text = role;
  }
  switch (event.hook_event_name) {
    case "Stop":
      // Blocking this event WOULD work — it is the one place a block keeps
      // the turn alive rather than ending it, and that is how mail travelled
      // here at first. What it also does is file the message as an error.
      // claude's Stop aggregator collects both channels into one list and
      // continues on either, but only a block is additionally pushed onto
      // the ERROR list — which then raises `Stop hook error occurred · ctrl+o
      // to see`, suppressed from the second block of a turn onward and so
      // shown on the first delivery of every turn. A teammate's question is
      // not an error, and the person watching the pane was being told it was.
      // (Measured on 2.1.261.)
      return additionalContextReply("Stop", text);
    case "PostToolBatch":
      // The mid-turn door — and the event where a block does not merely cost
      // something, it destroys the delivery. claude words the pair itself: a
      // blocked `Stop` "prevents Claude from stopping, continues the
      // conversation", a blocked `PostToolBatch` "stops the agentic loop
      // before the next model call". Its runner agrees — a blocking answer
      // yields `hook_stopped_continuation` and returns `{reason:
      // "hook_stopped"}`, so the words reach the SCREEN and the model is
      // never asked again. Sent that way, mail ended the very turn it was
      // meant to steer, which is what shipped here first.
      //
      // `additionalContext`, in this event's own words: "return
      // additionalContext via hookSpecificOutput to inject context once for
      // the whole batch". The runner appends it to the messages the NEXT
      // model request carries — precisely the request this hook runs before,
      // which is what makes the delivery mid-turn. (Measured on 2.1.261.)
      return additionalContextReply("PostToolBatch", text);
    case "UserPromptSubmit":
      return additionalContextReply("UserPromptSubmit", text);
    case "SessionStart":
      // The one that spares a starting pane the terminal entirely. A
      // freshly spawned agent has no turn of its own and reports nothing,
      // so its briefing used to wait for a nudge typed into a CLI that had
      // not finished booting — observed twice, the nudge left sitting in
      // the composer while the pane looked broken. This fires during
      // startup, before the first turn, and needs no keystroke at all.
      return additionalContextReply("SessionStart", text);
    default:
      // Every other armed event (per-tool `PostToolUse`, Notification, the
      // subagent brackets) reports a fact and can carry nothing back.
      return null;
  }
};
