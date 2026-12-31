import {
  CARRIED_RECORD,
  type AgentPermissionMode,
  type AgentStatusEvent,
  type ProgramStatus,
  type StatusReceipt,
  type StatusNormalizer,
  isJsonRecord,
} from "@keepdeck/plugin-api";
import { normalizeStatusBatch } from "./statusNormalization";
import {
  acrossSessionChange,
  activityWord,
  answerResolves,
  endingVerdict,
  processStarted,
  reconcileVerdict,
  reduceMode,
  reduceStatus,
  survivesSessionChange,
  type PaneActivity,
  type PaneMode,
  type PaneStatus,
} from "../domain/status";
import { log } from "../ipc/log";
import { statusPayloadLabel } from "./statusPayloadLabel";

/** An edge's own instant as a log reads it: local wall-clock, to the
 * millisecond — the same clock the log lines' own stamps use, so a source
 * time can be put beside the moment it was applied. */
function clock(at: number): string {
  const d = new Date(at);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}.${String(d.getMilliseconds()).padStart(3, "0")}`;
}

/** Why a reconcile ended nothing, in a log line's words. */
const RECONCILE_SKIP_WORDS = {
  "pane-not-running": "the pane shows no running turn",
  "started-after": "a turn started after the store's last ending",
} as const;

/** Why an ending changed nothing, in a log line's words. */
const REFUSAL_WORDS = {
  "already-ended": "the turn had already ended",
  "older-than-phase": "older than the running phase",
  "older-than-held-end": "older than the ending already held",
} as const;

function projectMap<T, V>(source: ReadonlyMap<string, T>, read: (value: T) => V): ReadonlyMap<string, V> {
  const result = new Map<string, V>();
  for (const [id, value] of source) result.set(id, read(value));
  return result;
}

/** Each published set keeps its own insertion order, even across a clear
 * and re-add between reads. Never hand out the live set. */
function paneMembership() {
  const members = new Set<string>();
  let snapshot: ReadonlySet<string> | undefined;
  return {
    has: (id: string) => members.has(id),
    set(id: string, present: boolean): boolean {
      if (members.has(id) === present) return false;
      if (present) members.add(id);
      else members.delete(id);
      snapshot = undefined;
      return true;
    },
    snapshot() {
      if (members.size === 0) return undefined;
      return snapshot ??= new Set(members);
    },
  };
}

/**
 * The owner of live agent-status state — one per app, outside React, the
 * sibling of `paneUsage`. Verified bridge reports funnel through
 * [`report`] (the status channel authenticates tokens BEFORE calling — this
 * store never sees an unverified payload); views read the snapshot via
 * `useSyncExternalStore`.
 *
 * A FACTORY rather than module state so each test builds a fresh instance
 * with no teardown hook; the app's one instance lives in the runtime
 * (`createAppRuntime`), beside the deck store and the orchestrator, and
 * reaches consumers as a value — never as an importable module singleton.
 *
 * The tracker owns coordination only: per-CLI meaning lives in the plugin
 * normalizers registered per agent id, folding lives in the pure domain
 * reducer. Everything here is runtime-only, never persisted — activity
 * describes a live process, and a persisted "working" would resurrect next
 * launch as a lie.
 */

export interface StatusSnapshot {
  /** A bound conversation may need approval while another is on screen.
   * This is for notifications only. Keys and displayed activity are local
   * to the foreground conversation. */
  readonly serviceApprovals?: ReadonlySet<string>;
  /** Foreground terminal prompts, as distinct from questions reported
   * by hooks while the program continues to work. */
  readonly programPrompts?: ReadonlySet<string>;
  panes: ReadonlyMap<string, PaneActivity>;
  /** The mode each pane's agent last said it runs in — absent until it says. */
  modes: ReadonlyMap<string, AgentPermissionMode>;
}

interface ActivityState {
  readonly activity: PaneActivity | undefined;
  readonly serviceApproval: boolean;
  readonly programPrompt: boolean;
}

type ActivityListener = (paneId: string, before: ActivityState, after: ActivityState) => void;
type Listener = (() => void) | { activity: ActivityListener };

interface TerminalReportScope {
  /** The binding can arrive while a hook's reply is in flight. */
  conversation(): string | null;
  program?: ProgramStatus;
  dismiss(record: ProgramStatus): void;
}

export interface AgentStatusTracker {
  /** Preview without publishing, then finish once the hook reply is known.
   * A cleared/replaced pane or a newer turn invalidates the pending result. */
  prepare(paneId: string, payload: unknown, at?: number, conversation?: string | null, terminal?: TerminalReportScope,
    trace?: (outcome: string) => void): {
    activity: PaneActivity | null;
    /** The report says the context was rebuilt just now. Never so for a
     * replay of a store's older records. */
    compacted: boolean;
    finish(reply?: string): void;
  };
  /** Register an agent's status normalizer; returns the unregister. A second
   * registration for the same id replaces the first (last plugin wins, the
   * contribution-registry convention). `eventOf` is the agent's own name for
   * a hook report's event, for the log line (`attributedEvent`); without
   * one a hook is logged as unreadable. */
  registerNormalizer(
    agentId: string,
    normalizer: StatusNormalizer,
    eventOf?: (payload: unknown) => string | null,
  ): () => void;
  /** Apply one VERIFIED bridge report. Unknown agents and unrecognizable
   * payloads are dropped silently — reporters are best-effort by design. */
  report(paneId: string, payload: unknown, at?: number): void;
  /** The user answered the question this pane's agent was parked on. What
   * that may resolve is [`answerResolves`]'s call; a pane it refuses is left
   * untouched, so this cannot invent activity. Narrow by construction rather
   * than by caller discipline. */
  answered(paneId: string, at?: number): void;
  /** Start a pane's activity over: its process was deliberately retired
   * (restart, suspend) and whatever the old one was doing is no longer a
   * fact about the pane. The orchestrator calls this at the same points it
   * clears usage; the tracker never reaches back into the orchestrator. */
  clear(paneId: string): void;
  /** The host saw this pane's agent process come up. What that makes of the
   * pane is [`processStarted`]'s call: `started`, unless the agent already
   * spoke. Ask it only for an agent with a status voice. */
  started(paneId: string, at?: number): void;
  /** The pane's agent changed conversations in the same process (`/clear`,
   * `/new`, a session picked inside the CLI). What survives is
   * [`acrossSessionChange`]'s call — for the state the pane holds, and for
   * a report held across the change ([`survivesSessionChange`]). The mode
   * goes, as with [`clear`]. */
  sessionChanged(paneId: string, at?: number): void;
  activityOf(paneId: string): PaneActivity | undefined;
  modeOf(paneId: string): AgentPermissionMode | undefined;
  /** Changes exactly when the map returned by getActivities changes. */
  activityRevision(): number;
  getActivities(): ReadonlyMap<string, PaneActivity>;
  /** The live snapshot (stable between changes — the `useSyncExternalStore`
   * snapshot contract). */
  getSnapshot(): StatusSnapshot;
  /** Notify on every snapshot change (the `useSyncExternalStore` contract). */
  subscribe(listener: () => void): () => void;
  /** One pane's activity or service approval changed, including removal. */
  onActivityChange(listener: ActivityListener): () => void;
  /** Notify only when this pane's selected value changes, including removal. */
  subscribePane(paneId: string, field: "activity" | "mode", listener: () => void): () => void;
  /** Tell me when a pane's CONTEXT was rebuilt — a compaction. Whatever the
   * deck told that agent may no longer be in front of it.
   *
   * Fired on the EDGE, not on a snapshot change: a compaction leaves an
   * ordinary pane's activity untouched (the fold returns the same object on
   * purpose), so anything watching the snapshot would never see one. */
  onContextRebuilt(listener: (paneId: string) => void): () => void;
}

export function createAgentStatusTracker(): AgentStatusTracker {
  // The FULL lane state per pane — activity plus the open agent-turn
  // brackets. Only the activity half reaches the snapshot: the brackets are
  // how the fold knows a closing turn is not an ending, not something to
  // render. Decoder checkpoints may exist before the first activity, so
  // lifecycle cleanup must not use the published map as a process roster.
  const statuses = new Map<string, PaneStatus>();
  // The mode each pane's agent last said, with when — the time stays here,
  // only the mode reaches the snapshot.
  const modes = new Map<string, PaneMode>();
  const programWaits = new WeakSet<PaneActivity>();
  type Received = { normalize: StatusNormalizer; receipt: StatusReceipt };
  const receipts = new Map<string, Received>();
  // A decoder may withdraw a program report only while that same report
  // still owns the current state. Keep its input for folding the replacement.
  type ProgramEffect = { record: ProgramStatus; before: PaneStatus | null; after: PaneStatus };
  const programEffects = new Map<string, ProgramEffect>();

  const approvals = paneMembership();
  const prompts = paneMembership();
  const activityOf = (id: string) => statuses.get(id)?.activity;
  const modeOf = (id: string) => modes.get(id)?.mode;

  // A render may still hold any published collection. Invalidate only the
  // changed fields and project the private records on the next full read.
  let revision = 0;
  let activities: StatusSnapshot["panes"] | undefined;
  let modeSnapshot: StatusSnapshot["modes"] | undefined;
  let snapshot: StatusSnapshot | undefined;

  function getActivities() {
    return activities ??= projectMap(statuses, (status) => status.activity);
  }

  function getSnapshot(): StatusSnapshot {
    if (snapshot) return snapshot;
    const serviceApprovals = approvals.snapshot();
    const programPrompts = prompts.snapshot();
    modeSnapshot ??= projectMap(modes, (mode) => mode.mode);
    snapshot = {
      panes: getActivities(),
      modes: modeSnapshot,
      ...(serviceApprovals && { serviceApprovals }),
      ...(programPrompts && { programPrompts }),
    };
    return snapshot;
  }

  function paneActivity(id: string): ActivityState {
    return {
      activity: activityOf(id),
      serviceApproval: approvals.has(id),
      programPrompt: prompts.has(id),
    };
  }

  const listeners = new Set<Listener>();
  const paneListeners = {
    activity: new Map<string, Set<() => void>>(),
    mode: new Map<string, Set<() => void>>(),
  };
  const rebuilt = new Set<(paneId: string) => void>();
  const normalizers = new Map<string, StatusNormalizer>();
  const eventNamers = new Map<string, (payload: unknown) => string | null>();
  const epochs = new Map<string, object>();
  // One per process behind a pane: replaced only when the process is
  // retired (clear), never by a new turn — so a report held across a
  // restart is told apart from one a newer turn of its own process overtook.
  const lifetimes = new Map<string, object>();
  // One per conversation of that process: replaced when its agent changes
  // conversations, and with the process. A report held across a change
  // speaks for the conversation it left, of which only `ready` is still
  // true ([`survivesSessionChange`]).
  const generations = new Map<string, number>();
  const decoderStates = new Map<string, { normalize: StatusNormalizer; state: unknown }>();
  let lastReceived = -Infinity;

  function subscribe(listener: Listener) {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  }

  /**
   * The time this tracker stamps on what it receives itself — a hook's
   * report, the user's answer: never earlier than the last stamp it handed
   * out. The fold reads an ending older than the phase it would end as the
   * turn BEFORE that phase, and a receipt time is safe to compare only while
   * it runs forward in the order edges arrive. The wall clock does not:
   * macOS's timed steps it, backwards too — by 59 to 122 ms, five times in
   * one day on the machine where a turn-end landing across one left a pane
   * on "waiting" (task-567). Across a step back the stamps hold still until
   * the clock catches up.
   */
  function receivedNow(): number {
    lastReceived = Math.max(lastReceived, Date.now());
    return lastReceived;
  }

  /** Each batch owns one pane. Brackets and mode timestamps are private,
   * so advancing them alone keeps every published reference intact. */
  function commit(paneId: string, status: PaneStatus | null, mode: PaneMode | null, approval?: boolean): void {
    const before = paneActivity(paneId);
    const activityChanged = before.activity !== status?.activity;
    const modeChanged = modeOf(paneId) !== mode?.mode;
    const approvalChanged = approval !== undefined && approvals.set(paneId, approval);
    if (status) statuses.set(paneId, status);
    else statuses.delete(paneId);
    if (mode) modes.set(paneId, mode);
    else modes.delete(paneId);

    if (!activityChanged && !modeChanged && !approvalChanged) return;
    if (activityChanged) {
      prompts.set(paneId, status !== null && programWaits.has(status.activity));
      activities = undefined;
      revision++;
    }
    if (modeChanged) modeSnapshot = undefined;
    snapshot = undefined;
    // Capture both sides before a listener can publish another change,
    // even for this same pane.
    const after = (activityChanged || approvalChanged) && paneActivity(paneId);
    const notify = [...listeners];
    if (activityChanged) notify.push(...(paneListeners.activity.get(paneId) ?? []));
    if (modeChanged) notify.push(...(paneListeners.mode.get(paneId) ?? []));
    for (const listener of notify) {
      if (typeof listener === "function") listener();
      else if (after) listener.activity(paneId, before, after);
    }
  }

  /**
   * Fold an ordered batch into a pane's lane state, publishing only once.
   * Every edge lands here whoever
   * minted it — a plugin normalizer reading a hook envelope, or the host
   * seeing the user answer — so "what an edge does to a pane" keeps the pure
   * reducer as its single answer. An edge the fold absorbs comes back as the
   * SAME object and stops here, without a store write.
   */
  function apply(
    paneId: string, edges: readonly AgentStatusEvent[], cause: string,
    report?: { prompt: boolean; approval?: boolean; terminal?: TerminalReportScope; replace?: ProgramEffect; received?: Received },
  ): PaneActivity | undefined {
    const previous = statuses.get(paneId) ?? null;
    const modeBefore = modes.get(paneId) ?? null;
    const replace = report?.replace;
    let next = replace ? replace.before : previous;
    if (replace) {
      programEffects.delete(paneId);
      report?.terminal?.dismiss(replace.record);
      if (report?.received) receipts.set(paneId, report.received);
    }
    let mode = modeBefore;
    let visibleBefore = previous;
    for (const edge of edges) {
      // The mode has its own fold: it says nothing about what the pane does.
      if (edge.kind === "permission-mode") {
        mode = reduceMode(mode, edge);
        continue;
      }
      next = reduceStatus(next, edge);
      explain(paneId, visibleBefore, edge, next, cause);
      visibleBefore = next;
    }
    const record = report?.terminal?.program;
    if (record && next && report?.received?.receipt.confirmByProgram === record) {
      const prior = programEffects.get(paneId);
      programEffects.set(paneId, { record, before: prior?.after === previous ? prior.before : previous, after: next });
    }
    if (report?.prompt && next?.activity.state === "waiting" && next.activity !== previous?.activity) {
      programWaits.add(next.activity);
    }
    if (next === previous && mode === modeBefore && report?.approval === undefined) return next?.activity;
    if (mode && mode.mode !== modeBefore?.mode) {
      log.info(
        "web:status",
        `${paneId}: mode ${modeBefore?.mode ?? "as launched"} → ${mode.mode} by permission-mode@${clock(mode.at)} (${cause})`,
      );
    }
    commit(paneId, next, mode, report?.approval);
    return next?.activity;
  }

  /**
   * The log's account of one folded edge — the only record of WHY a pane
   * reads what it reads. One line when the activity changed, with the edge
   * and its source time; one when an ending changed nothing, or was held.
   * Everything else (a tool completing mid-turn, a re-asserted wait) folds
   * to the same object and says nothing, so a turn costs a few lines.
   * Kinds and times only: no record body ever reaches the log.
   */
  function explain(
    paneId: string,
    before: PaneStatus | null,
    edge: AgentStatusEvent,
    after: PaneStatus | null,
    cause: string,
  ): void {
    const verdict = endingVerdict(before, edge, after);
    const what = `${edge.kind}@${clock(edge.at)} (${cause})`;
    if (verdict?.kind === "refused") {
      const since = before?.activity.state === "working" || before?.activity.state === "waiting"
        ? `, since ${clock(before.activity.since)}` : "";
      log.info("web:status", `${paneId}: ${what} refused — ${REFUSAL_WORDS[verdict.reason]}${since}`);
      return;
    }
    if (verdict?.kind === "held") {
      log.info("web:status", `${paneId}: ${what} held — ${verdict.open} agent turn(s) still open`);
      return;
    }
    if (after?.activity === before?.activity) return;
    log.info(
      "web:status",
      `${paneId}: ${activityWord(before?.activity)} → ${activityWord(after?.activity)} by ${what}`,
    );
  }

  /**
   * A reconcile — the tail's replay of a store's latest turn boundaries —
   * may only END the turn the pane shows running (`reconcileVerdict`). Its
   * replay never opens an epoch or replaces live state. The adapter may
   * confirm the current request from a matching prompt left in the file.
   */
  function reconcile(
    paneId: string,
    previous: PaneStatus | null,
    events: readonly AgentStatusEvent[],
    cause: string,
    confirm: () => void,
  ) {
    const verdict = reconcileVerdict(previous, events);
    if (verdict?.kind === "skip") {
      log.info("web:status", `${paneId}: ${cause} ends nothing — ${RECONCILE_SKIP_WORDS[verdict.reason]}`);
    }
    const ending = verdict?.kind === "end" ? verdict.edge : null;
    const preview = ending ? reduceStatus(previous, ending) : previous;
    return {
      activity: preview?.activity ?? null,
      compacted: false,
      finish() {
        if (statuses.get(paneId) !== previous) return;
        if (ending) apply(paneId, [ending], cause);
        else if (previous?.activity.state === "working" || previous?.activity.state === "waiting" ||
          (previous?.activity.state === "failed" && previous.activity.error === "unknown")) confirm();
      },
    };
  }

  function prepare(
    paneId: string, payload: unknown, at = receivedNow(), conversation?: string | null, terminal?: TerminalReportScope,
    trace?: (outcome: string) => void,
  ) {
    const previous = statuses.get(paneId) ?? null;
    const ignored = (outcome: string) => ({
      activity: previous?.activity ?? null, compacted: false,
      finish() { trace?.(`${outcome} activity=${statuses.get(paneId)?.activity.state ?? "none"}`); },
    });
    if (!isJsonRecord(payload) || typeof payload.agent !== "string") return ignored("unreadable");
    const agent = payload.agent;
    const normalize = normalizers.get(agent);
    if (!normalize) return ignored("no-normalizer");
    // One root-file drain is ordered and atomic; only the plugin reads its
    // records. In particular, no subscriber sees the abort between turns.
    const payloads = payload.kind === "store.batch"
      ? (Array.isArray(payload.records) ? payload.records : []).map((record: unknown) => ({
          agent, kind: CARRIED_RECORD, record,
        }))
      : [payload];
    const stateNow = () => {
      const held = decoderStates.get(paneId);
      return held?.normalize === normalize ? held.state : undefined;
    };
    const generation = generations.get(paneId) ?? 0;
    const origin = terminal ? programEffects.get(paneId) : undefined;
    const normalizeAll = (received: Received | undefined, reply?: string) => {
      const receipt = received?.normalize === normalize ? received.receipt : undefined;
      const current = statuses.get(paneId) ?? null;
      const verified = origin && origin === programEffects.get(paneId) &&
        origin.after === current && origin.record === receipt?.confirmByProgram;
      return normalizeStatusBatch(normalize, payloads, at, stateNow(), reply, payload.contextOnly === true,
        conversation === undefined ? undefined : {
          conversation: terminal?.conversation() ?? conversation, previous: current, reconcile: payload.reconcile === true,
        }, payload.reconcile === true || payload.contextOnly === true ? undefined : {
          generation: generations.get(paneId) ?? 0, activity: current?.activity.state,
          checkpoint: receipt?.state, program: verified ? origin.record : undefined,
        });
    };
    const label = () => statusPayloadLabel(payload, eventNamers.get(agent)?.(payload) ?? null);
    const priorReceipt = receipts.get(paneId);
    const initial = normalizeAll(priorReceipt);
    if (initial.unmatched) log.info("web:status", `${paneId}: unmatched turn failure (${label()})`);
    if (payload.reconcile === true) {
      const checkpoint = stateNow();
      return reconcile(paneId, previous, initial.events, label(), () => {
        if (initial.confirmed !== undefined && normalizers.get(agent) === normalize && stateNow() === checkpoint) {
          decoderStates.set(paneId, { normalize, state: initial.confirmed });
        }
      });
    }
    // Give each write its own identity, even when a decoder reuses a value.
    // Settlement sees the same input unless another report updated it.
    const installed = initial.receipt && !initial.retract ? { normalize, receipt: initial.receipt } : undefined;
    if (installed) receipts.set(paneId, installed);
    const edges = initial.events;
    const approval = payload.kind === "service.status" && conversation && payload.session === conversation
      ? payload.attention === "permission" && payload.active === true : undefined;
    if (approval === undefined && !initial.retract && !initial.dismiss && edges.length === 0 && initial.state === stateNow()) {
      return ignored(installed ? "receipt-only" : "no-edge");
    }
    // Announced NOW, not at finish: the hook reporting a compaction may be a
    // mail ask, answered between the two, and what a rebuild re-states has
    // to be queued before that answer is taken.
    const compacted = edges.some((edge) => edge.kind === "context-compacted");
    if (compacted) {
      for (const listener of [...rebuilt]) listener(paneId);
    }
    const preview = edges.reduce(reduceStatus, initial.retract && origin ? origin.before : previous);
    if (!epochs.has(paneId) || (preview !== previous && edges.some((edge) =>
      edge.kind === "turn-start" || edge.kind === "turn-observed"))) {
      epochs.set(paneId, {});
    }
    const epoch = epochs.get(paneId);
    if (!lifetimes.has(paneId)) lifetimes.set(paneId, {});
    const lifetime = lifetimes.get(paneId);
    function fold(
      events: readonly AgentStatusEvent[], noEdge: string, report?: Parameters<typeof apply>[3], disposition = "",
    ) {
      const before = statuses.get(paneId)?.activity;
      const after = events.length || report ? apply(paneId, events, label(), report) : before;
      if (!trace) return;
      const outcome = before !== after ? "changed" : events.length ? "unchanged" : noEdge;
      const edges = events.length ? ` edges=${events.map((edge) => edge.kind).join(",")}` : "";
      trace(`${disposition}${outcome} activity=${after?.state ?? "none"}${edges}`);
    }
    let finished = false;
    return {
      activity: preview?.activity ?? null,
      compacted,
      finish(reply?: string) {
        if (finished) return;
        finished = true;
        if (lifetimes.get(paneId) !== lifetime || normalizers.get(agent) !== normalize) {
          trace?.("discarded owner-changed");
          return;
        }
        if ((generations.get(paneId) ?? 0) !== generation) {
          // The agent changed conversations while this report was held for
          // its answer — claude's SessionStart asks for mail, and the binding
          // of the conversation it opened can land first. What it says of a
          // turn is the old conversation's; that the agent is at its prompt
          // is true of the new one too.
          const kept = normalizeAll(receipts.get(paneId), reply).events.filter(survivesSessionChange);
          fold(kept, "discarded", undefined, "conversation-changed ");
          return;
        }
        if (epochs.get(paneId) !== epoch) {
          // A newer turn overtook this report, so what it says about the
          // turn is stale. The mode it says is still this process's own
          // word, and the mode's fold refuses one older than the word in
          // hand — the first mode a held prompt reported is not lost.
          const modes = normalizeAll(receipts.get(paneId), reply).events.filter((edge) => edge.kind === "permission-mode");
          fold(modes, "discarded", undefined, "newer-turn ");
          return;
        }
        // Rebase decoding on the latest committed checkpoint: metadata can
        // arrive while a hook reply is in flight. Preview never consumed it.
        const currentReceipt = receipts.get(paneId);
        const settled = normalizeAll(installed && installed === currentReceipt ? priorReceipt : currentReceipt, reply);
        if (settled.dismiss) terminal?.dismiss(settled.dismiss);
        const checkpointChanged = settled.state !== stateNow();
        if (settled.state === undefined) decoderStates.delete(paneId);
        else decoderStates.set(paneId, { normalize, state: settled.state });
        // A delayed start must not overwrite a newer wait or ending. Once
        // other evidence has arrived it obeys the source-time start guard.
        const current = statuses.get(paneId) ?? null;
        const guarded = settled.events.map((edge): AgentStatusEvent =>
          current !== previous && edge.kind === "turn-start"
            ? { kind: "turn-observed", at: edge.at } : edge);
        const prompt = payload.kind === "program.status" && isJsonRecord(payload.record) && payload.record.state === "blocked";
        fold(guarded, checkpointChanged ? "checkpoint-only" : installed ? "receipt-only" : "no-edge",
          { prompt, approval, terminal, replace: settled.retract ? origin : undefined,
          received: settled.receipt && { normalize, receipt: settled.receipt },
        });
      },
    };
  }

  return {
    prepare,
    registerNormalizer(agentId, normalizer, eventOf) {
      normalizers.set(agentId, normalizer);
      if (eventOf) eventNamers.set(agentId, eventOf);
      else eventNamers.delete(agentId);
      return () => {
        if (normalizers.get(agentId) === normalizer) {
          normalizers.delete(agentId);
          eventNamers.delete(agentId);
        }
      };
    },

    report(paneId, payload, at = receivedNow()) {
      prepare(paneId, payload, at).finish();
    },

    answered(paneId, at = receivedNow()) {
      // What an answer may resolve is the domain's call, next to the fold
      // that reads the same edge from an agent — asking it here in a second
      // spelling is how the two readings drift apart.
      const effect = programEffects.get(paneId);
      const current = statuses.get(paneId);
      if (effect && effect.after === current && receipts.get(paneId)?.receipt.confirmByProgram === effect.record) return;
      if (!answerResolves(current?.activity ?? null)) return;
      apply(paneId, [{ kind: "resumed", at }], "answered in the deck");
    },

    clear(paneId) {
      epochs.delete(paneId);
      receipts.delete(paneId);
      programEffects.delete(paneId);
      lifetimes.delete(paneId);
      generations.delete(paneId);
      decoderStates.delete(paneId);
      // The mode goes with the activity: what the old process said of itself
      // is no fact about the next one, which starts from its own launch.
      commit(paneId, null, null, false);
    },

    started(paneId, at = receivedNow()) {
      const previous = statuses.get(paneId) ?? null;
      const next = processStarted(previous, at);
      if (next === previous) return;
      log.info("web:status", `${paneId}: ${activityWord(previous?.activity)} → ${activityWord(next.activity)} — the process is up`);
      commit(paneId, next, modes.get(paneId) ?? null);
    },

    sessionChanged(paneId, at = receivedNow()) {
      // The process lives on: a report held from before is told apart by its
      // generation, not dropped with a lifetime.
      epochs.delete(paneId);
      receipts.delete(paneId);
      programEffects.delete(paneId);
      generations.set(paneId, (generations.get(paneId) ?? 0) + 1);
      decoderStates.delete(paneId);
      const previous = statuses.get(paneId) ?? null;
      const next = acrossSessionChange(previous, at);
      if (next?.activity !== previous?.activity) {
        log.info("web:status", `${paneId}: ${activityWord(previous?.activity)} → ${activityWord(next?.activity)} — a new conversation`);
      }
      // The mode, as at a retire: what the old conversation's agent said of
      // itself is restated by the new one.
      commit(paneId, next, null, false);
    },

    activityOf,
    modeOf,
    activityRevision: () => revision,
    getActivities,
    getSnapshot,
    subscribe,
    onActivityChange: (activity) => subscribe({ activity }),

    subscribePane(paneId, field, listener) {
      const byPane = paneListeners[field];
      const group = byPane.get(paneId) ?? new Set<() => void>();
      if (group.size === 0) byPane.set(paneId, group);
      group.add(listener);
      return () => {
        if (group.delete(listener) && group.size === 0) byPane.delete(paneId);
      };
    },

    onContextRebuilt(listener) {
      rebuilt.add(listener);
      return () => {
        rebuilt.delete(listener);
      };
    },
  };
}
