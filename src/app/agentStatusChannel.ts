import {
  admittedNormalizer, asNonEmptyString, isJsonRecord,
  type AgentContribution, type AgentStatus, type ProgramStatus, type StatusNormalizer,
} from "@keepdeck/plugin-api";
import { log } from "../ipc/log";
import { onAgentStatus } from "../ipc/status";
import type { AgentStatusTracker } from "./agentStatusTracker";
import type { DeckWatch } from "./deckStore";
import type { PaneAttribution } from "./paneAttribution";
import type { PaneSessionState } from "./ptyManager";
import { attributedEvent } from "./statusPayloadLabel";
import { createVerifiedPaneReports } from "./verifiedPaneReports";
import type { HookReplies } from "./mail/hookReply";
import type { Entry } from "../ipc/generated/terminal/Entry";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { TerminalWindow } from "./terminalWindow";

/** Only the terminal channel constructs this. A JSON bridge envelope cannot
 * select the terminal decoder, nor can a program record enter hook handover. */
class ProgramReport {
  readonly kind = "program.status";
  readonly agent: string;
  readonly record: ProgramStatus;

  constructor(agent: string, record: ProgramStatus) {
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
  subscribe(listener: () => void): () => void;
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
      normalizer = (payload, at, context) => payload instanceof ProgramReport
        ? status.program?.normalize(payload.record, at, context?.state) ?? null
        : bridge(payload, at, context);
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

  const conversationOf = (paneId: string) => {
    for (const workspace of deck.getSnapshot().workspaces) {
      const pane = workspace.panes.find(({ id }) => id === paneId);
      if (pane) return pane.session?.id;
    }
    return undefined;
  };

  const reports = createVerifiedPaneReports(attribution, {
    label: "status report",
    subscribe: onAgentStatus,
    processOf: (paneId) => sessions.state(paneId).kind,
    apply: (paneId, payload, { stillUp, terminalId }) => {
      // Handover reads a fresh preview, but observers see only the resolved
      // state: a delivered continuation is not a completed turn.
      const process = sessions.state(paneId);
      const bound = conversationOf(paneId);
      const store = storeSession(payload);
      if ((store && bound && store !== bound) ||
          (process.kind === "live" && terminalId !== undefined && terminalId !== process.session)) {
        log.info("web:status", `${paneId}: report from a retired terminal or conversation`);
        return;
      }
      const live = process.kind === "live" && terminalId !== undefined && terminalId === process.session;
      const hook = isJsonRecord(payload) && payload.event !== undefined;
      const conversation = live && bound && (hook || store === bound) ? bound : null;
      const pending = tracker.prepare(paneId, payload, undefined, conversation);
      if (pending.compacted && terminalId !== undefined && store) storeCompacted?.(paneId, terminalId, store);
      const answered = expectAsk(paneId, payload);
      const finish = (reply?: string) => {
        try {
          // The lane's own rule, asked again: the process can end inside an
          // awaited reply, and a late fold would put activity back on a pane
          // its exit already cleared.
          if (disposed || !stillUp()) return;
          const current = sessions.state(paneId);
          if (terminalId !== undefined && current.kind === "live" && current.session !== terminalId) return;
          if (live && current.kind !== "live") return;
          if (conversation && conversationOf(paneId) !== conversation) return;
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
  function deliver(id: string, agentType: string, record: ProgramStatus): void {
    const program = declaring.get(agentType)?.program;
    if (!program) return;
    if (record.app === program.app || (record.app === null && record.state === "clear")) {
      const active = tracker.getSnapshot().panes.get(id)?.state;
      if (record.state === "error" && active !== "working" && active !== "waiting") return;
      tracker.report(id, new ProgramReport(agentType, record));
    }
  }

  /** Whether the agent's own terminal record says it is still blocked. */
  function saysBlocked(paneId: string, session: SessionId | null | undefined): boolean {
    const record = session == null ? undefined : roots.get(session)?.record;
    if (record?.state !== "blocked") return false;
    return deck.getSnapshot().workspaces.some(({ panes }) =>
      panes.some(({ id, agentType }) => id === paneId && declaring.get(agentType)?.program?.app === record.app));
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
  let terminalsByPane = new Map<string, SessionId>();
  function syncProcesses(rebound?: string): void {
    const occupied = new Map<string, SessionId>();
    // Metadata can exist before a published activity. Sweep the pane roster,
    // not the activity snapshot, or a restarted pane inherits the old mode.
    for (const workspace of deck.getSnapshot().workspaces) {
      for (const { id, agentType } of workspace.panes) {
        const { kind, session } = sessions.state(id);
        const previous = terminalsByPane.get(id);
        // A fast exit can be the first time we learn the terminal id.
        if ((kind === "live" || kind === "exited") && session != null) occupied.set(id, session);
        const released = previous !== undefined && previous !== occupied.get(id);
        if (released) attribution.releaseTerminal(id, previous);
        if (kind === "exited" || kind === "failed" || released) {
          tracker.clear(id);
        }
        if (kind === "live" && declaring.has(agentType)) {
          if (sessions.canReport(id)) tracker.started(id);
          const root = session == null ? undefined : roots.get(session);
          if (root && (!root.delivered || rebound === id)) {
            root.delivered = true;
            deliver(id, agentType, root.record);
          }
        }
      }
    }
    terminalsByPane = occupied;
  }
  const unsubscribeSessions = sessions.subscribe(() => syncProcesses());
  const unsubscribeBegun = sessions.onSessionBegan?.(syncProcesses);
  syncProcesses();

  // PTY ids are unique per launch. Even a late fact from the same pane's
  // previous process cannot name its replacement. A bare launch can speak
  // this protocol without a bridge.
  const unsubscribePrograms = terminals?.subscribe((fact) => {
    if (disposed) return;
    if (fact.kind === "freed" || fact.kind === "fell") roots.delete(fact.session);
    if (fact.kind !== "programStatus") return;
    const { app, state, id: recordId, reason, progress } = fact;
    const record = { app, state, id: recordId, reason, progress };
    const root = { record, delivered: false };
    if (recordId === null) {
      if (state === "working" || state === "blocked") roots.set(fact.session, root);
      else roots.delete(fact.session);
    }
    for (const workspace of deck.getSnapshot().workspaces) {
      for (const { id, agentType } of workspace.panes) {
        const process = sessions.state(id);
        if (process.kind !== "live" || process.session !== fact.session) continue;
        root.delivered = true;
        deliver(id, agentType, record);
        return;
      }
    }
  });

  // The user's own approval answer. Some CLIs report the prompt but not
  // its resolution — measured on codex 0.146, the next hook after its approval
  // prompt is the approved tool's COMPLETION, and claude's normalizer states
  // the same gap — so a pane keeps claiming "Needs approval" for as long as
  // the approved command runs. This is the only edge the host mints from
  // what it SEES rather than from what an agent says, which is why it
  // belongs here beside the reports and not in a plugin.
  //
  // Reading the question back is not answering it, so navigation resolves
  // nothing; other keys may resolve an approval. Text — a paste, a drop,
  // dictation — answers nothing either, as no key was pressed. Tool-backed questions are
  // excluded by answerResolves: typing text or advancing one question is not
  // a submitted answer. Erring that way for approvals is
  // deliberate: a wait cleared early self-corrects on claude (its idle nudge
  // re-raises) and is settled by the agent's own edge on codex, while a wait
  // left standing over an answered prompt is the silent lie this exists to
  // remove.
  //
  // Escape is the one key whose meaning we cannot read: it answers codex's
  // "No, and tell Codex what to do differently", and it INTERRUPTS claude.
  // Both readings are handled without distinguishing them — this edge is
  // stamped when the key is pressed, so an abort's marker (which the tailer
  // stamps with its own, later time) is never absorbed as stale and still
  // settles the pane on "Interrupted". The cost is a moment of "Working"
  // in between.
  //
  // An agent whose terminal record says `blocked` needs none of this: it
  // reports the end of the wait itself. A key may have answered only the
  // first of several prompts, and the agent does not repeat a record that
  // did not change (kimi 2.11), so a wait cleared here would stay cleared.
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
      unsubscribePrograms?.();
      roots.clear();
      unsubscribeKeys();
      reports.dispose();
      for (const unregister of normalizerDisposers) unregister();
      normalizerDisposers = [];
    },
  };
}
