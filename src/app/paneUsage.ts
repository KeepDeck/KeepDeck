import { isJsonRecord } from "@keepdeck/plugin-api";
import { mergePaneReplay, mergePaneUsage, samePaneUsage, type NormalizedUsage, type PaneUsage, type UsageNormalizer } from "../domain/usage";
import type { LimitsClaim } from "../ipc/generated/limits/LimitsClaim";
import { claimOf } from "./limitsIntake";
import { reportTimes } from "./usageProvenance";

/**
 * The owner of what each pane's session tells of itself: its context, its
 * tokens, its cost. Verified bridge reports funnel through
 * [`PaneUsageStore.report`] (the channel authenticates tokens BEFORE calling
 * — this store never sees an unverified payload), which also hands on what a
 * report says of anything else: calls for the ledger, stores to follow, and
 * the agent's limits.
 *
 * It lives and dies with panes, in memory only. The normalizers live with the
 * agent plugins — each registers its own through the agents contribution;
 * this store merges.
 */
export interface PaneUsageSnapshot {
  panes: ReadonlyMap<string, PaneUsage>;
}

/** What a report carries besides a pane's live state. */
export interface ReportCarried extends Pick<NormalizedUsage, "calls" | "links"> {
  /** From this report only. Never inherited from the merged view. */
  usedTokens?: number;
  /** The session its calls belong to, when the report says. */
  sessionId?: string;
  /** What its conversation runs on now. Never from a replay, which tells of
   * the past. */
  runsOn?: NormalizedUsage["runsOn"];
  /** When its agent reported (unix ms); absent when it says nothing of the
   * pane's session. */
  reportedAt?: number;
  /** What it says of the agent's limits; null for nothing. */
  claim: LimitsClaim | null;
}

export interface PaneUsageStore {
  /** Register an agent's usage normalizer; returns the unregister. A second
   * registration for the same id replaces the first (last plugin wins, the
   * contribution-registry convention). */
  registerNormalizer(agentId: string, normalizer: UsageNormalizer): () => void;
  /** Apply one VERIFIED bridge report, and answer what it carries besides
   * the live state it applied. Unknown agents and unrecognizable payloads are
   * dropped silently — reporters are best-effort by design.
   *
   * `payload.catchUp` (a host-owned transport key, set by the tailer) marks
   * a replay of the EXISTING session file at arm time: it can fill and MERGE
   * gaps but never beat LIVE data from this run. Every tailed event has an
   * honest `sourceAt` plus a `sourceMtimeMs` fallback; a replay with neither
   * is stamped at epoch, so it cannot relabel unknown old data as current. */
  report(paneId: string, payload: unknown, at?: number): ReportCarried | null;
  /** Drop the usage of panes that no longer exist. */
  retainPanes(liveIds: ReadonlySet<string>): void;
  /** Start a pane's telemetry lifetime over. Used when its session
   * generation changes or its process is deliberately retired. Live
   * provenance must reset too, so a resumed session's catch-up can seed the
   * empty pane again. */
  clearPane(paneId: string): void;
  /** Accept a binding for a new session generation without erasing a report
   * from that same generation if filesystem delivery happened to overtake
   * the earlier `session.bound` envelope. */
  beginPaneSession(paneId: string, sessionId: string): void;
  /** The live snapshot (stable between changes — the `useSyncExternalStore`
   * snapshot contract). */
  getSnapshot(): PaneUsageSnapshot;
  /** Notify on every snapshot change (the `useSyncExternalStore` contract). */
  subscribe(listener: () => void): () => void;
}

/** `onAnew` is told of each pane that starts over, or is gone: what else
 * was known of its session goes by it too. */
export function createPaneUsage(onAnew: (paneId: string) => void = () => {}): PaneUsageStore {
  let panes: ReadonlyMap<string, PaneUsage> = new Map();
  let snapshot: PaneUsageSnapshot = { panes };
  const listeners = new Set<() => void>();
  /** The panes that received LIVE (not replayed) data this run. A replay
   * merges like any report — the tailer splits one arm into complementary
   * partial events — but must never beat what a live source already said.
   * Gating on map membership instead once dropped the second half of every
   * replay. */
  const live = new Set<string>();
  /** The panes heard of since they last started over. */
  const heard = new Set<string>();
  const normalizers = new Map<string, UsageNormalizer>();

  function put(next: ReadonlyMap<string, PaneUsage>): void {
    panes = next;
    snapshot = { panes };
    for (const listener of [...listeners]) listener();
  }

  function forget(paneId: string): void {
    live.delete(paneId);
    heard.delete(paneId);
    onAnew(paneId);
  }

  const store: PaneUsageStore = {
    registerNormalizer(agentId, normalizer) {
      normalizers.set(agentId, normalizer);
      return () => {
        if (normalizers.get(agentId) === normalizer) {
          normalizers.delete(agentId);
        }
      };
    },

    report(paneId, payload, at = Date.now()) {
      if (!isJsonRecord(payload) || typeof payload.agent !== "string") return null;
      const { agent } = payload;
      const normalize = normalizers.get(agent);
      if (!normalize) return null;
      const replay = payload.catchUp === true;
      const { at: reportedAt, takenAt } = reportTimes(payload, at);
      const result = normalize(payload, reportedAt);
      if (!result) return null;

      heard.add(paneId);
      if (result.pane) {
        const current = panes.get(paneId);
        const next =
          replay && live.has(paneId) && current
            ? mergePaneReplay(current, result.pane)
            : mergePaneUsage(current, result.pane);
        if (!replay) live.add(paneId);
        // Merged, not replaced: codex splits model and numbers across
        // events; Claude splits live cost/limits from transcript token
        // cumulatives. A merge that restates the pane is no change: the
        // pane keeps its object, and nobody is told.
        if (!current || !samePaneUsage(current, next)) {
          put(new Map(panes).set(paneId, next));
        }
      }
      // The session the calls belong to: the one a tail was armed for (the
      // host's transport key), else the one the report itself names. Never
      // the pane's session at arrival — a late report of the session the
      // pane just left is still that session's.
      const sessionId =
        typeof payload.session === "string" && payload.session !== ""
          ? payload.session
          : result.pane?.sessionId;
      return {
        calls: result.calls,
        ...(!replay && result.pane?.context?.usedTokens !== undefined && { usedTokens: result.pane.context.usedTokens }),
        links: result.links,
        ...(!replay && result.runsOn && { runsOn: result.runsOn }),
        ...(sessionId ? { sessionId } : {}),
        ...(result.pane ? { reportedAt: result.pane.reportedAt } : {}),
        claim: claimOf(result, { agent, pane: paneId, replay, takenAt }),
      };
    },

    retainPanes(liveIds) {
      for (const id of [...heard]) {
        if (!liveIds.has(id)) forget(id);
      }
      const kept = [...panes].filter(([id]) => liveIds.has(id));
      if (kept.length < panes.size) put(new Map(kept));
    },

    clearPane(paneId) {
      forget(paneId);
      if (!panes.has(paneId)) return;
      const next = new Map(panes);
      next.delete(paneId);
      put(next);
    },

    beginPaneSession(paneId, sessionId) {
      if (panes.get(paneId)?.sessionId === sessionId) return;
      store.clearPane(paneId);
    },

    getSnapshot: () => snapshot,

    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
  return store;
}
