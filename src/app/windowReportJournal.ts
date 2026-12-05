import {
  accountWindowKeys,
  decodeWindowReport,
  encodeWindowReport,
  pruneReports,
  reportAlive,
  shouldRecord,
  storedReportKey,
  type WindowReport,
} from "../domain/usage/reportJournal";
import { windowObservation, type AccountUsage } from "../domain/usage";
import {
  appendUsageReports,
  compactUsageReports,
  loadUsageReports,
} from "../ipc/usageReports";
import type { UsageManager } from "./usageManager";

export interface WindowReportsSnapshot {
  ready: boolean;
  /** Reports per window identity (see windowReportKey), reportedAt order. */
  byKey: ReadonlyMap<string, readonly WindowReport[]>;
}

interface WindowReportJournalDeps {
  ipc: {
    loadUsageReports(): Promise<string[]>;
    appendUsageReports(lines: string[]): Promise<void>;
    compactUsageReports(lines: string[]): Promise<void>;
  };
  usage: {
    getSnapshot(): { accounts: ReadonlyMap<string, AccountUsage> };
    subscribe(listener: () => void): () => void;
  };
  now?(): number;
}

/** The provider-report journal manager: watches the usage store and turns
 * every accepted account report into durable journal lines, applying the
 * domain's write policy (changes + heartbeats, never chatter). A factory —
 * the runtime owns the app instance, tests build their own over fakes. */
export function createWindowReportJournal(deps: WindowReportJournalDeps) {
  const now = deps.now ?? (() => Date.now());
  const byKey = new Map<string, WindowReport[]>();
  let snapshot: WindowReportsSnapshot = { ready: false, byKey: new Map() };
  const listeners = new Set<() => void>();
  let initialization: Promise<void> | null = null;
  let unsubscribe: (() => void) | null = null;
  let writes: Promise<void> = Promise.resolve();
  let disposed = false;
  /** In-session retention: pruning trims memory on every append; the FILE
   * is rewritten only once enough dead lines accumulate. */
  let prunedSinceCompact = 0;
  const COMPACT_AFTER_PRUNED = 256;

  const emit = () => {
    snapshot = { ready: true, byKey: new Map(byKey) };
    for (const listener of [...listeners]) listener();
  };

  const queueAppend = (lines: string[]) => {
    writes = writes
      .catch(() => {})
      .then(() => deps.ipc.appendUsageReports(lines))
      // Best-effort: a failed append costs pace history, never the app.
      .catch(() => {});
  };

  /** Fold the CURRENT usage snapshot into the journal — one candidate per
   * reported window, filtered by the domain's write policy. */
  const capture = () => {
    if (disposed || !snapshot.ready) return;
    const at = now();
    const lines: string[] = [];
    for (const [agent, account] of deps.usage.getSnapshot().accounts) {
      if (account.kind !== "reported") continue;
      // Every window with its key, in the account's order.
      for (const [window, entry] of accountWindowKeys(agent, account.windows)) {
        const { reportedAt, flightMs } = windowObservation(account, window, at);
        const next: WindowReport = {
          agent,
          windowMinutes: window.windowMinutes ?? null,
          ...(window.scope !== undefined ? { scope: window.scope } : {}),
          usedPct: Math.min(100, Math.max(0, window.usedPct)),
          // A future-stamped report would poison the key forever (the
          // replay guard rejects everything after it) — the observation
          // takes it as now. A window a partial report left alone is as old
          // as its reading:
          // re-stamped with the account, it would journal a stale figure
          // as a fresh one, and its heartbeats would fake a flat pace.
          reportedAt,
          // How long after that the provider can still have looked — what
          // tells a turnover from a correction made just before the reset.
          ...(flightMs !== undefined ? { flightMs } : {}),
          resetsAt: window.resetsAt ?? null,
          ...(account.sourcePaneId ? { sourcePaneId: account.sourcePaneId } : {}),
        };
        // A record already beyond its own retention (a cached account
        // restored hours later) must never enter the journal: pruning it
        // back out would leave an empty series whose replay guard has
        // nothing to stand on — the same line then re-appends forever.
        if (!reportAlive(next, at)) continue;
        // Filed as keyed — by its meter, or by its position — so the record
        // reads back under the very key it was written to.
        if (entry.meter !== undefined) next.meter = entry.meter;
        else if (entry.ordinal) next.ordinal = entry.ordinal;
        const key = entry.key;
        const kept = byKey.get(key);
        const last = kept?.[kept.length - 1];
        if (!shouldRecord(last, next)) continue;
        // Copy-on-write (consumers memoize on array identity), pruned as it
        // grows — retention is continuous, not a boot-only ceremony.
        const grown = kept ? [...kept, next] : [next];
        const trimmed = pruneReports(grown, at);
        prunedSinceCompact += grown.length - trimmed.length;
        // The record just passed reportAlive at the same instant, so
        // trimmed can never be empty — but an empty series must never be
        // stored regardless: the replay guard would have nothing to stand
        // on and the same line would re-append forever.
        if (trimmed.length > 0) byKey.set(key, trimmed);
        lines.push(encodeWindowReport(next));
      }
    }
    if (lines.length > 0) {
      queueAppend(lines);
      if (prunedSinceCompact >= COMPACT_AFTER_PRUNED) {
        prunedSinceCompact = 0;
        const survivors = [...byKey.values()].flat().map(encodeWindowReport);
        writes = writes
          .catch(() => {})
          .then(() => deps.ipc.compactUsageReports(survivors))
          .catch(() => {});
      }
      emit();
    }
  };

  const init = (): Promise<void> => {
    if (initialization) return initialization;
    initialization = deps.ipc
      .loadUsageReports()
      .then((loaded) => {
        if (disposed) return;
        let torn = false;
        for (const line of loaded) {
          const report = decodeWindowReport(line);
          if (!report) {
            torn = true;
            continue;
          }
          const key = storedReportKey(report);
          const kept = byKey.get(key);
          if (kept) kept.push(report);
          else byKey.set(key, [report]);
        }
        let pruned = false;
        for (const [key, reports] of byKey) {
          reports.sort((a, b) => a.reportedAt - b.reportedAt);
          const survivors = pruneReports(reports, now());
          if (survivors.length !== reports.length) {
            pruned = true;
            if (survivors.length > 0) byKey.set(key, [...survivors]);
            else byKey.delete(key);
          }
        }
        if (torn || pruned) {
          const lines = [...byKey.values()].flat().map(encodeWindowReport);
          writes = writes
            .catch(() => {})
            .then(() => deps.ipc.compactUsageReports(lines))
            .catch(() => {});
        }
        emit();
        capture(); // the store may already hold reports from boot catch-up
      })
      .catch(() => {
        if (disposed) return;
        // An unreadable journal starts empty — pace returns with reports.
        emit();
        capture(); // same boot catch-up fold as the success path
      });
    return initialization;
  };

  return {
    start() {
      // Revivable: a start after dispose subscribes again instead of
      // silently producing a dead journal.
      disposed = false;
      unsubscribe ??= deps.usage.subscribe(capture);
      void init();
    },
    getSnapshot: (): WindowReportsSnapshot => snapshot,
    subscribe(listener: () => void): () => void {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    dispose() {
      disposed = true;
      unsubscribe?.();
      unsubscribe = null;
    },
  };
}

export type WindowReportJournal = ReturnType<typeof createWindowReportJournal>;

/** The app's journal over the real IPC and the RUNTIME's usage store —
 * the store is a runtime-owned value, not module state, so the journal is
 * constructed where that value lives (createAppRuntime) and reaches the
 * React hook through the runtime context. */
export function createAppWindowReportJournal(
  usage: UsageManager,
): WindowReportJournal {
  return createWindowReportJournal({
    ipc: { loadUsageReports, appendUsageReports, compactUsageReports },
    usage,
  });
}
