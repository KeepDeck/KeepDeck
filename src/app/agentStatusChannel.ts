import {
  admittedNormalizer, asNonEmptyString, isJsonRecord,
  type AgentContribution, type AgentStatus, type ProgramStatus, type StatusNormalizer,
} from "@keepdeck/plugin-api";
import { log } from "../ipc/log";
import { onAgentStatus } from "../ipc/status";
import type { AgentStatusTracker } from "./agentStatusTracker";
import type { DeckWatch } from "./deckStore";
import type { PaneAttribution } from "./paneAttribution";
import { paneAddress } from "./paneAddress";
import type { PaneSessionState } from "./ptyManager";
import { attributedEvent } from "./statusPayloadLabel";
import { createVerifiedPaneReports } from "./verifiedPaneReports";
import type { HookReplies } from "./mail/hookReply";
import type { Entry } from "../ipc/generated/terminal/Entry";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { SessionBinding } from "./sessionBinding";
import type { TerminalWindow } from "./terminalWindow";

/** Only the terminal channel constructs this. A JSON bridge envelope cannot
 * select the terminal decoder, nor can a program record enter hook handover. */
class ProgramReport {
  readonly kind: "program.status" | "program.unavailable";
  readonly agent: string;
  readonly record: ProgramStatus | null;

  constructor(agent: string, record: ProgramStatus | null) {
    this.kind = record ? "program.status" : "program.unavailable";
    this.agent = agent;
    this.record = record;
  }
}

/** The session whose store a report's records were read from; null for what a
 * hook said, which carries its event instead. */
function storeSession(payload: unknown): string | null {
  if (!isJsonRecord(payload) || payload.event !== undefined) return null;
  return asNonEmptyString(payload.session) ?? null;
}

export interface AgentStatusChannel {
  dispose(): void;
}

/** The agents registry as the channel reads it: each agent's status
 * declaration, and when the set changes. The contribution registry is one;
 * a test's list of declarations is another, with nothing else to fake. */
export interface StatusDeclarationsPort {
  list(): readonly { readonly entry: Pick<AgentContribution, "id" | "status"> }[];
  subscribe(listener: () => void): () => void;
}

/** The slice of the session registry the channel needs: when processes
 * change, whether one is dead — and whether it can speak at all. */
export interface SessionLivenessPort {
  paneOf(session: SessionId): string | null;
  subscribe(listener: (paneId: string) => void): () => void;
  /** After the new binding has reached the deck. */
  onBound?: SessionBinding["subscribe"];
  /** After replacing a conversation inside the same terminal. */
  onSessionBegan?(listener: (paneId: string) => void): () => void;
  state(paneId: string): { kind: PaneSessionState["kind"]; session?: SessionId | null };
  /** Whether the pane's process was launched able to report: its plan armed
   * the bridge (`planReports`). A bare launch (task-572) was not, and says
   * nothing ever. */
  canReport(paneId: string): boolean;
}

/** What a person entered, per pane — the host's only evidence that a HUMAN
 * acted, and injected like every other signal so the composition root
 * names each lane that feeds the tracker. */
export interface PaneKeyPort {
  subscribe(listener: (paneId: string, entry: Entry) => void): () => void;
}

/**
 * App-lifetime wiring of agent status into the tracker — the sibling of
 * [`createUsageChannel`], with the same duties folded into one module
 * because its tail reports arrive on the same verified bus as hooks:
 *
 * - plugin `status.normalize` declarations ⇄ tracker registrations;
 * - the user's own answer to a waiting agent, read off their keystrokes —
 *   the one edge minted from what the host SEES rather than from what an
 *   agent reports, for approval prompts without an answer event;
 * - bridge reports through the shared verification — WITH the live-process
 *   requirement: activity is a claim about a running process, and a hook
 *   envelope that outlives its process (a Stop racing a crash) must not
 *   paint "finished" over the crash;
 * - tracker hygiene as PROCESSES die or come up. A pane that leaves the
 *   deck is the machine's to retire, through the pane lifecycle — every way
 *   a pane leaves retires it — so nothing here follows the deck's roster.
 *   "Activity describes a live process" is enforced here, at the store's
 *   edge, in both directions (ingest gate + death sweep), so no render
 *   surface has to re-derive liveness its own way. The registry flips to
 *   `exited` before any terminal sink hears about it, so the sweep also
 *   catches an exit whose pane's view happens to be unmounted. The same
 *   sweep tells the tracker a process is up, which a pane whose agent has
 *   said nothing yet reads as `started`.
 */
export function createAgentStatusChannel(
  deck: Pick<DeckWatch, "getSnapshot">,
  agents: StatusDeclarationsPort,
  tracker: AgentStatusTracker,
  sessions: SessionLivenessPort,
  attribution: PaneAttribution,
  keys: PaneKeyPort,
  /** Answer a report that is also a QUESTION — a turn-end hook asking
   * whether mail is waiting. Called in the same breath as the fold, and
   * deliberately so: the pane's status and the decision to keep it running
   * are one answer, and two handlers would let a pane be marked finished by
   * one while the other was still deciding to keep it working. Absent in
   * tests and while the feature is off; a payload that asks nothing never
   * reaches it. */
  answerAsk: HookReplies["answer"] = () => {},
  /** Tell the mail side an answer is coming, BEFORE the fold that wakes its
   * subscribers — otherwise it types a nudge at a pane it is about to serve
   * for free. Returns the disarm; a payload that asks nothing arms nothing.
   * Remains armed until the reply and resolved activity have both settled. */
  expectAsk: (paneId: string, payload: unknown) => () => void = () => () => {},
  terminals?: Pick<TerminalWindow, "subscribe">,
  /** A conversation's own store said its context was rebuilt. A hook that
   * says so is not told here: it asks for the role in the same report
   * (`roleContext`), and hearing of one compaction twice would ask twice. */
  storeCompacted?: (paneId: string, terminalId: SessionId, conversation: string) => void,
): AgentStatusChannel {
  let disposed = false;
  let normalizerDisposers: (() => void)[] = [];
  let declaring = new Map<string, AgentStatus>();

  // One admitted normalizer per contribution, kept for as long as the
  // contribution lives: the tracker keys a pane's decoder checkpoint on the
  // normalizer's identity, and a fresh wrapper on every re-registration
  // would drop every checkpoint whenever ANY agent's plugin came or went.
  const admittedFor = new WeakMap<AgentStatus, StatusNormalizer>();
  const admitted = (status: AgentStatus): StatusNormalizer => {
    let normalizer = admittedFor.get(status);
    if (!normalizer) {
      const bridge = admittedNormalizer(status);
      normalizer = (payload, at, context) => {
        if (!(payload instanceof ProgramReport)) return bridge(payload, at, context);
        if (!payload.record) return status.program?.unavailable?.(at, context?.state) ?? null;
        return status.program?.normalize(payload.record, at, context?.state, context?.observation) ?? null;
      };
      admittedFor.set(status, normalizer);
    }
    return normalizer;
  };

  const registerNormalizers = () => {
    const previous = declaring;
    for (const unregister of normalizerDisposers) unregister();
    normalizerDisposers = [];
    const current = new Map<string, AgentStatus>();
    for (const { entry } of agents.list()) {
      if (!entry.status) continue;
      current.set(entry.id, entry.status);
      normalizerDisposers.push(
        tracker.registerNormalizer(entry.id, admitted(entry.status), (payload) =>
          payload instanceof ProgramReport ? null : attributedEvent(entry.status, payload),
        ),
      );
    }
    // An agent that LOST its status voice (plugin disabled) can never
    // resolve what it already said — its panes' activity would freeze at
    // the last edge for as long as the process lives, and every surface
    // would keep painting it. Silence over a frozen lie. A mere
    // re-activation replaces the normalizer and clears nothing.
    for (const agentId of previous.keys()) {
      if (current.has(agentId)) continue;
      for (const workspace of deck.getSnapshot().workspaces) {
        for (const pane of workspace.panes) {
          if (pane.agentType === agentId) tracker.clear(pane.id);
        }
      }
    }
    declaring = current;
  };
  registerNormalizers();
  const unsubscribeAgents = agents.subscribe(() => {
    if (disposed) return;
    registerNormalizers();
    // An agent that gained its voice has live panes nothing was said for.
    syncProcesses();
  });

  const paneOf = (paneId: string) => paneAddress(deck.getSnapshot().workspaces, paneId)?.pane;

  function traceStatus(id: string | null, session: SessionId | undefined, message: string) {
    log.info("web:status", `${id ?? "unmapped pane"}: pty=${session ?? "unknown"} ${message}`);
  }

  function sessionStartActor(agentType: string | undefined, payload: unknown) {
    if (agentType === undefined || !isJsonRecord(payload) || !isJsonRecord(payload.event)) return;
    try {
      const report = declaring.get(agentType)?.attribute(payload);
      if (report?.event === "SessionStart") return report.actor;
    } catch {
      // An unreadable event has no diagnostic label.
    }
  }

  // A service may announce the new conversation before the agent's
  // binding hook runs. Hold only the latest observation per pane until
  // both the terminal and the conversation are known. It never asks for mail.
  const early = new Map<string, {
    terminal: SessionId; conversation: string; payload: unknown; stillUp: () => boolean;
  }>();
  function deliverService(id: string) {
    const report = early.get(id);
    if (!report) return;
    const process = sessions.state(id);
    if (process.kind === "starting") return;
    if (process.kind !== "live" || process.session !== report.terminal || !report.stillUp()) {
      early.delete(id);
      return;
    }
    if (paneOf(id)?.session?.id !== report.conversation) return;
    early.delete(id);
    tracker.prepare(id, report.payload, undefined, report.conversation).finish();
  }
  const unsubscribeBound = sessions.onBound?.(({ paneId }) => deliverService(paneId));

  const reports = createVerifiedPaneReports(attribution, {
    label: "status report",
    subscribe: onAgentStatus,
    processOf: (paneId) => sessions.state(paneId).kind,
    onIgnored: ({ paneId, terminalId, payload }, reason) => {
      const actor = sessionStartActor(paneOf(paneId)?.agentType, payload);
      if (!actor) return false;
      traceStatus(paneId, terminalId, `SessionStart discarded ${reason} actor=${actor}`);
      return true;
    },
    apply: (paneId, payload, { stillUp, terminalId }) => {
      // Handover reads a fresh preview, but observers see only the resolved
      // state: a delivered continuation is not a completed turn.
      const process = sessions.state(paneId);
      const pane = paneOf(paneId);
      const bound = pane?.session?.id;
      const store = storeSession(payload);
      const actor = sessionStartActor(pane?.agentType, payload);
      const trace = actor ? (outcome: string) =>
        traceStatus(paneId, terminalId, `SessionStart ${outcome} actor=${actor}`) : undefined;
      trace?.(`received binding=${bound ? "present" : "absent"}`);
      if (isJsonRecord(payload) && payload.kind === "service.status") {
        if (terminalId === undefined || !store || !(
          payload.active === true || payload.active === false || payload.active === null
        )) return;
        early.set(paneId, { terminal: terminalId, conversation: store, payload, stillUp });
        deliverService(paneId);
        return;
      }
      if ((store && bound && store !== bound) ||
          (process.kind === "live" && terminalId !== undefined && terminalId !== process.session)) {
        if (trace) trace("discarded retired-terminal-or-conversation");
        else log.info("web:status", `${paneId}: report from a retired terminal or conversation`);
        return;
      }
      const live = process.kind === "live" && terminalId !== undefined && terminalId === process.session;
      const hook = isJsonRecord(payload) && payload.event !== undefined;
      const conversation = live && bound && (hook || store === bound) ? bound : null;
      const pending = tracker.prepare(paneId, payload, undefined, conversation,
        live && hook ? terminalScope(paneId, terminalId) : undefined, trace);
      if (pending.compacted && terminalId !== undefined && store) storeCompacted?.(paneId, terminalId, store);
      const answered = expectAsk(paneId, payload);
      const finish = (reply?: string) => {
        try {
          // The lane's own rule, asked again: the process can end inside an
          // awaited reply, and a late fold would put activity back on a pane
          // its exit already cleared.
          if (disposed) return;
          if (!stillUp()) { trace?.("discarded no-longer-admitted"); return; }
          const current = sessions.state(paneId);
          if (terminalId !== undefined && current.kind === "live" && current.session !== terminalId) {
            trace?.("discarded terminal-changed");
            return;
          }
          if (live && current.kind !== "live") { trace?.("discarded process-down"); return; }
          if (conversation && paneOf(paneId)?.session?.id !== conversation) {
            trace?.("discarded conversation-changed");
            return;
          }
          pending.finish(reply);
        } finally {
          answered();
        }
      };
      try {
        const reply = terminalId === undefined
          ? answerAsk(paneId, payload, pending.activity)
          : answerAsk(paneId, payload, pending.activity, terminalId);
        if (reply) void reply.then(finish, () => finish());
        else finish();
      } catch {
        finish();
      }
    },
  });

  // A root record belongs to the PTY. It can beat both the spawn reply and
  // the binding of a new conversation, which resets the plugin checkpoint.
  // Keep only the live root, never replay a result into another conversation.
  const roots = new Map<SessionId, { record: ProgramStatus; delivered: boolean }>();
  function terminalScope(id: string, session: SessionId, program?: ProgramStatus) {
    return {
      program,
      conversation: () => paneOf(id)?.session?.id ?? null,
      dismiss(record: ProgramStatus) {
        if (roots.get(session)?.record === record) roots.delete(session);
      },
    };
  }
  // Progress can repeat a root blocked record indefinitely. Keep the last
  // outcome per terminal, including roots still awaiting a pane.
  const recentProgramLogs = new Map<SessionId, string>();
  function traceProgram(id: string | null, session: SessionId, record: ProgramStatus, source: "incoming" | "replay") {
    const { state, reason } = record;
    if (record.id !== null || (state !== "blocked" && state !== "clear" && state !== "idle")) return undefined;
    const category = reason === "permission" || reason === "question" || reason === "auth" ? reason : "none";
    return (outcome: string) => {
      const message = `OSC 7501 root ${state}${state === "blocked" ? ` category=${category}` : ""} ${source} ${outcome}`;
      const key = `${id ?? "unmapped"} ${message}`;
      if (recentProgramLogs.get(session) === key) return;
      recentProgramLogs.delete(session);
      recentProgramLogs.set(session, key);
      if (recentProgramLogs.size > 128) {
        const oldest = recentProgramLogs.keys().next();
        if (!oldest.done) recentProgramLogs.delete(oldest.value);
      }
      traceStatus(id, session, message);
    };
  }
  function deliver(id: string, agentType: string, session: SessionId, record: ProgramStatus, source: "incoming" | "replay"): void {
    const trace = traceProgram(id, session, record, source);
    const program = declaring.get(agentType)?.program;
    if (!program) { trace?.("discarded no-decoder"); return; }
    if (record.app === program.app || (record.app === null && record.state === "clear")) {
      const active = tracker.getSnapshot().panes.get(id)?.state;
      if (record.state === "error" && active !== "working" && active !== "waiting") return;
      if (!trace && record.id === null) recentProgramLogs.delete(session);
      tracker.prepare(id, new ProgramReport(agentType, record), undefined, undefined, terminalScope(id, session, record), trace).finish();
    } else trace?.("discarded app-mismatch");
  }

  /** Whether the agent's own terminal record says it is still blocked. */
  function saysBlocked(paneId: string, session: SessionId | null | undefined): boolean {
    const record = session == null ? undefined : roots.get(session)?.record;
    if (record?.state !== "blocked") return false;
    const pane = paneOf(paneId);
    return pane !== undefined && declaring.get(pane.agentType)?.program?.app === record.app;
  }

  // What a pane's process tells the tracker, in both directions.
  //
  // A dead process's activity is no longer a fact about the pane — clear
  // it the moment the registry says so. `exited` is the process that ran
  // and died; `failed` is the spawn that never made it — ingest accepts
  // reports while `starting` (a hook can beat the spawn promise), so a
  // rejected spawn can leave accepted activity behind, and without this
  // rung it would render forever. The orchestrator's own retire owns the
  // deliberate teardowns (suspend, close, restart).
  //
  // A live one is a fact too: the agent is up. Said only where a voice can
  // reach the deck — an agent with a status contribution, in a process its
  // plan armed to report. `started` promises that a turn, when one comes,
  // will report itself, and an agent that reports nothing would read
  // "Started" through every turn it ever ran.
  const terminalsByPane = new Map<string, SessionId>();
  function syncProcess(id: string, agentType: string | undefined, rebound = false): void {
    const { kind, session } = sessions.state(id);
    const previous = terminalsByPane.get(id);
    // A fast exit can be the first time we learn the terminal id.
    const current = (kind === "live" || kind === "exited") ? session : null;
    if (current != null) terminalsByPane.set(id, current);
    else terminalsByPane.delete(id);
    const released = previous !== undefined && previous !== current;
    if (released) attribution.releaseTerminal(id, previous);
    if (kind === "exited" || kind === "failed" || released) tracker.clear(id);
    if (!rebound) deliverService(id);
    if (kind !== "live" || !agentType || !declaring.has(agentType)) return;
    if (sessions.canReport(id)) tracker.started(id);
    const root = session == null ? undefined : roots.get(session);
    if (session != null && root && (!root.delivered || rebound)) {
      root.delivered = true;
      deliver(id, agentType, session, root.record, "replay");
    }
  }

  // Only initial registration and a changed set of agent contributions
  // need the whole roster. Process and conversation signals name one pane.
  function syncProcesses(): void {
    for (const workspace of deck.getSnapshot().workspaces) {
      for (const pane of workspace.panes) syncProcess(pane.id, pane.agentType);
    }
  }
  const unsubscribeSessions = sessions.subscribe((id) => syncProcess(id, paneOf(id)?.agentType));
  const unsubscribeBegun = sessions.onSessionBegan?.((id) => syncProcess(id, paneOf(id)?.agentType, true));
  syncProcesses();

  function livePane(id: string | null, session: SessionId) {
    if (id === null) return;
    const process = sessions.state(id);
    return process.kind === "live" && process.session === session ? paneOf(id) : undefined;
  }

  // PTY ids are unique per launch. Even a late fact from the same pane's
  // previous process cannot name its replacement. A bare launch can speak
  // this protocol without a bridge.
  const unsubscribePrograms = terminals?.subscribe((fact) => {
    if (disposed) return;
    if (fact.kind === "freed" || fact.kind === "fell") {
      roots.delete(fact.session);
      recentProgramLogs.delete(fact.session);
      if (fact.kind === "fell") {
        const pane = livePane(sessions.paneOf(fact.session), fact.session);
        if (pane && declaring.get(pane.agentType)?.program?.unavailable) {
          tracker.prepare(pane.id, new ProgramReport(pane.agentType, null)).finish();
        }
      }
      return;
    }
    if (fact.kind !== "programStatus") return;
    const { app, state, id: recordId, reason, progress } = fact;
    const record = { app, state, id: recordId, reason, progress };
    const root = { record, delivered: false };
    if (recordId === null) {
      if (state === "working" || state === "blocked") roots.set(fact.session, root);
      else roots.delete(fact.session);
    }
    const id = sessions.paneOf(fact.session);
    const traceUnrouted = () => traceProgram(id, fact.session, record, "incoming")?.(
      state === "blocked" ? "cached awaiting-live-pane" : "discarded no-live-pane",
    );
    const pane = livePane(id, fact.session);
    if (!pane) { traceUnrouted(); return; }
    root.delivered = true;
    deliver(pane.id, pane.agentType, fact.session, record, "incoming");
  });

  // Some agents report an approval prompt and stay silent until the command
  // finishes. A key can resolve that wait early. Navigation and pasted text
  // leave it open, and answerResolves keeps questions open until submission.
  // Escape can also interrupt a turn. A later abort still settles the pane.
  //
  // A terminal reporting `blocked` owns the end of its wait. A key may
  // answer only the first of several prompts. The same blocked record may
  // never repeat, so clearing the wait here could hide the remaining ones.
  const unsubscribeKeys = keys.subscribe((paneId, entry) => {
    // Same live-process requirement the report lane carries, for the same
    // reason: a key pressed at a pane whose session has not started goes
    // nowhere, so it answered nothing. The dead cases need no check — the
    // sweep above clears their activity outright.
    const { kind, session } = sessions.state(paneId);
    if (kind !== "live" || entry.kind !== "key" || entry.navigation) return;
    if (!saysBlocked(paneId, session)) tracker.answered(paneId);
  });

  return {
    dispose() {
      if (disposed) return;
      disposed = true;
      unsubscribeAgents();
      unsubscribeSessions();
      unsubscribeBegun?.();
      unsubscribeBound?.();
      early.clear();
      unsubscribePrograms?.();
      roots.clear();
      unsubscribeKeys();
      reports.dispose();
      for (const unregister of normalizerDisposers) unregister();
      normalizerDisposers = [];
    },
  };
}
