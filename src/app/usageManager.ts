import {
  foldAccount,
  gateAccountClaim,
  reportState,
  mergePaneReplay,
  mergePaneUsage,
  observed,
  samePaneUsage,
  type AccountUsage,
  type AccountState,
  type ApiActivity,
  type NormalizedUsage,
  type PaneUsage,
  type UsageNormalizer,
} from "../domain/usage";
import { usageSourceTimestamp } from "./usageProvenance";
import { isJsonRecord } from "@keepdeck/plugin-api";

/**
 * The owner of live usage state. Verified bridge reports funnel through
 * [`UsageManager.report`] (the channel hook authenticates tokens BEFORE
 * calling — this store never sees an unverified payload); `useUsage` reads
 * the snapshot via `useSyncExternalStore`.
 *
 * Two maps, two lifetimes: `accounts` (per provider, freshest-wins across
 * that provider's panes) OUTLIVES panes — closing the reporting pane must
 * not blank the chip; `panes` entries die with their pane
 * ([`UsageManager.retainPanes`]). Everything is runtime-only, never
 * persisted here (persistence subscribes from outside).
 *
 * A FACTORY, like the status tracker beside it: the app's one instance
 * lives in `createAppRuntime` and reaches consumers as a value; each test
 * builds a fresh instance instead of resetting a shared one.
 *
 * Normalizers are registered per agent id — by the channel hook, from each
 * CLI plugin's `usage` contribution: the plugin owns its payload schema,
 * this store owns none of it.
 */

export interface UsageSnapshot {
  accounts: ReadonlyMap<string, AccountUsage>;
  /** Each account with when its set of windows was last stated whole
   * ([`AccountState`]) — what the cache keeps. A new map whenever either
   * part moves; `accounts` only when an account does. */
  accountStates: ReadonlyMap<string, AccountState>;
  panes: ReadonlyMap<string, PaneUsage>;
}

/** What a report carries besides a pane's live state. */
export interface ReportCarried extends Pick<NormalizedUsage, "calls" | "links"> {
  /** The session its calls belong to, when the report says. */
  sessionId?: string;
}

export interface UsageManager {
  /** Register an agent's usage normalizer; returns the unregister. A second
   * registration for the same id replaces the first (last plugin wins, the
   * contribution-registry convention). */
  registerNormalizer(agentId: string, normalizer: UsageNormalizer): () => void;
  /** Apply one VERIFIED bridge report, and answer what it carries besides
   * the live state it applied: the calls it reports, the session they
   * belong to when the report says, and the stores it names (null for
   * none). Unknown agents and unrecognizable payloads are dropped silently
   * — reporters are best-effort by design.
   *
   * `payload.catchUp` (a host-owned transport key, set by the tailer) marks
   * a replay of the EXISTING session file at arm time. Every tailed event
   * has an honest `sourceAt` plus `sourceMtimeMs` fallback; both replay and
   * live account claims use that provenance so delivery order cannot beat a
   * newer poll. A replay with no valid source time is stamped at epoch: it
   * can fill an empty store but cannot relabel unknown old data as current.
   * The replay mark remains a stronger guard: replay can fill and MERGE
   * gaps but never beat LIVE data from this run.
   *
   * A normalizer that declares `accountActivity` opts its account claim out
   * of all of that: the claim counts only behind fresh API activity from
   * this pane, dated by receipt, and a replay never counts. */
  report(paneId: string, payload: unknown, at?: number): ReportCarried | null;
  /** Apply an account-level document that arrived OUTSIDE the pane pipeline
   * — a native limits source or a session store swept at boot. Freshest-wins
   * like every account claim. `arrivedAt`: when the answer to a reading the
   * host asked for came back; without it, the report is a session's, read
   * when it says. */
  setAccount(provider: string, account: AccountUsage, arrivedAt?: number): void;
  /** Restore a cached account state — folded by the same rules as any
   * report, so it makes no difference whether it lands before or after a
   * live one. */
  restoreAccount(provider: string, state: AccountState): void;
  /** Drop pane usage for panes that no longer exist. Account state stays —
   * the windows describe the account, not the pane that reported them. */
  retainPanes(liveIds: ReadonlySet<string>): void;
  /** Start a pane's telemetry lifetime over. Used when its session
   * generation changes or its process is deliberately retired. Account
   * state survives: it describes the provider account, not this pane. Live
   * provenance must reset too so a resumed session's catch-up can seed the
   * empty pane again. */
  clearPane(paneId: string): void;
  /** Accept a binding for a new session generation without erasing a report
   * from that same generation if filesystem delivery happened to overtake
   * the earlier `session.bound` envelope. */
  beginPaneSession(paneId: string, sessionId: string): void;
  /** The live snapshot (stable between changes — the `useSyncExternalStore`
   * snapshot contract). */
  getSnapshot(): UsageSnapshot;
  /** Notify on every snapshot change (the `useSyncExternalStore` contract). */
  subscribe(listener: () => void): () => void;
}

export function createUsageManager(): UsageManager {
  let accounts: ReadonlyMap<string, AccountUsage> = new Map();
  let accountStates: ReadonlyMap<string, AccountState> = new Map();
  let panes: ReadonlyMap<string, PaneUsage> = new Map();
  let snapshot: UsageSnapshot = { accounts, accountStates, panes };
  const listeners = new Set<() => void>();
  /** Provenance: keys that received LIVE (non-replay) data this run. A
   * catch-up replay merges like any report — the tailer deliberately splits
   * one arm into complementary partial events — but must never beat what a
   * live source already said. Gating on map membership instead of
   * provenance once dropped the second half of every replay (review
   * finding). */
  const liveAccounts = new Set<string>();
  /** Fold one account state in ([`foldAccount`]); whether the state moved. */
  const foldIn = (provider: string, incoming: AccountState): boolean => {
    const current = accountStates.get(provider);
    const next = foldAccount(current, incoming);
    if (next === current) return false;
    accountStates = new Map(accountStates).set(provider, next);
    if (next.account !== current?.account) accounts = new Map(accounts).set(provider, next.account);
    return true;
  };
  const livePanes = new Set<string>();
  /** Per pane: the API counters its last counted claim was witnessed at
   * ([`gateAccountClaim`]). Runtime-only by design — a restart, a new
   * session or a retired process starts unknown, so a first sighting can
   * never pass old limits off as new. */
  const activity = new Map<string, ApiActivity>();
  const normalizers = new Map<string, UsageNormalizer>();

  function emit(): void {
    snapshot = { accounts, accountStates, panes };
    for (const listener of [...listeners]) listener();
  }

  const manager: UsageManager = {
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
      const provider = payload.agent;
      const normalize = normalizers.get(provider);
      if (!normalize) return null;
      const catchUp = payload.catchUp === true;
      // When the report says it was taken; a file's mtime only stands in.
      const takenAt = usageSourceTimestamp(payload.sourceAt, at);
      const sourceAt = takenAt ?? usageSourceTimestamp(payload.sourceMtimeMs, at);
      const result = normalize(payload, sourceAt ?? (catchUp ? 0 : at));
      if (!result) return null;

      const gated = gateAccountClaim(activity.get(paneId), result, {
        catchUp,
        receivedAt: at,
      });
      if (gated.baseline) activity.set(paneId, gated.baseline);
      const account = gated.account;

      let changed = false;
      if (account && !(catchUp && liveAccounts.has(provider))) {
        if (!catchUp) liveAccounts.add(provider);
        const claimed: AccountUsage =
          account.kind === "reported"
            ? { ...account, sourcePaneId: paneId }
            : account;
        // Read by its own time — or, where a gate admits it by receipt,
        // distrusting a file's mtime, by a capture time it states.
        const readBy = Math.min(claimed.reportedAt, takenAt ?? Infinity);
        if (foldIn(provider, reportState(observed(claimed, readBy)))) changed = true;
      }
      if (result.pane) {
        const current = panes.get(paneId);
        const next =
          catchUp && livePanes.has(paneId) && current
            ? mergePaneReplay(current, result.pane)
            : mergePaneUsage(current, result.pane);
        if (!catchUp) livePanes.add(paneId);
        // Merged, not replaced: codex splits model and numbers across
        // events; Claude splits live cost/limits from transcript token
        // cumulatives. A merge that restates the pane is no change: the
        // pane keeps its object, and nobody is told.
        if (!current || !samePaneUsage(current, next)) {
          panes = new Map(panes).set(paneId, next);
          changed = true;
        }
      }
      if (changed) emit();
      if (!result.calls && !result.links) return null;
      // The session the calls belong to: the one a tail was armed for (the
      // host's transport key), else the one the report itself names. Never
      // the pane's session at arrival — a late report of the session the
      // pane just left is still that session's.
      const sessionId =
        typeof payload.session === "string" && payload.session !== ""
          ? payload.session
          : result.pane?.sessionId;
      return { calls: result.calls, links: result.links, ...(sessionId ? { sessionId } : {}) };
    },

    setAccount(provider, account, arrivedAt) {
      if (foldIn(provider, reportState(observed(account, arrivedAt)))) emit();
    },

    restoreAccount(provider, state) {
      if (foldIn(provider, state)) emit();
    },

    retainPanes(liveIds) {
      for (const id of [...livePanes]) {
        if (!liveIds.has(id)) livePanes.delete(id);
      }
      for (const id of [...activity.keys()]) {
        if (!liveIds.has(id)) activity.delete(id);
      }
      if (![...panes.keys()].some((id) => !liveIds.has(id))) return;
      const next = new Map<string, PaneUsage>();
      for (const [id, usage] of panes) {
        if (liveIds.has(id)) next.set(id, usage);
      }
      panes = next;
      emit();
    },

    clearPane(paneId) {
      livePanes.delete(paneId);
      activity.delete(paneId);
      if (!panes.has(paneId)) return;
      const next = new Map(panes);
      next.delete(paneId);
      panes = next;
      emit();
    },

    beginPaneSession(paneId, sessionId) {
      if (panes.get(paneId)?.sessionId === sessionId) return;
      manager.clearPane(paneId);
    },

    getSnapshot() {
      return snapshot;
    },

    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
  return manager;
}
