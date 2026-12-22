import { errorMessage } from "@keepdeck/plugin-api";
import type { UsageRow } from "../domain/usage/history/event";
import type { UsageLedger } from "../domain/usage/history/ledger";
import type { LedgerStatus } from "../ipc/generated/usage/LedgerStatus";
import { log } from "../ipc/log";
import { usageSubscribe, type UsageAsk, type UsageLedgerTold } from "../ipc/usageStatus";

export interface UsageHistorySnapshot {
  /** There is something to show: the rows, or why there are none. */
  ready: boolean;
  /** The rows, and the view a derived value is keyed on (see
   * {@link UsageLedger}): a new view per change of the rows, never an array
   * copy. */
  ledger: UsageLedger;
  /** How the ledger stands; null until it said. The same object for as long
   * as it stands the same way. */
  status: LedgerStatus | null;
  /**
   * Whether `ledger.events` covers everything the ledger ever recorded.
   * Two states publish a ready snapshot over history the page does not hold:
   *
   * - the store cannot be read, and the rows are the initial empty list;
   * - the store left out history it could not read.
   *
   * A reader that only displays the rows can ignore this. A reader that
   * writes a durable decision from their ABSENCE cannot: it would be acting
   * on "the user has never done this" when the truth is "this build cannot
   * see what they did".
   */
  complete: boolean;
  /** Since when usage is booked per model; rows before it count each session
   * as one sum. Null until the rows are in, or for a ledger that has none of
   * those. */
  perModelSince: number | null;
}

/** The ledger's channel — injected, so tests build an instance over a fake
 * instead of mocking modules. */
export type SubscribeUsage = typeof usageSubscribe;

/** The ledger as it stands for a page that cannot hear it. */
const UNHEARD: LedgerStatus = { loading: true, trouble: { code: "stopped" }, limited: null, delayed: 0, heldBack: 0, files: { awards: null, digest: null, activity: null } };

/** The page's copy of the usage ledger, kept as the core tells it: all the
 * rows, then each changed row in the place of the one with its id. Nothing is
 * decided here. A factory (not module globals): each instance owns its whole
 * state, so tests construct fresh ones. */
export function createUsageHistoryManager(subscribeLedger: SubscribeUsage) {
  let events: UsageRow[] = [];
  /** Where each row stands in `events`, by its id. */
  let places = new Map<string, number>();
  let snapshot: UsageHistorySnapshot = {
    ready: false,
    ledger: { events, version: 0 },
    status: null,
    complete: false,
    perModelSince: null,
  };
  let rev = 0;
  let subscribed: Promise<void> | null = null;
  const listeners = new Set<() => void>();
  const askListeners = new Set<(ask: UsageAsk) => void>();

  function publish(next: Partial<UsageHistorySnapshot>): void {
    snapshot = { ...snapshot, ...next };
    for (const listener of [...listeners]) listener();
  }

  function put(row: UsageRow): void {
    const at = places.get(row.eventId) ?? events.length;
    places.set(row.eventId, at);
    events[at] = row;
  }

  function hear({ status: told, rev: now, change }: UsageLedgerTold): void {
    rev = now;
    const ready = snapshot.ready || change !== null || told.trouble !== null;
    const status = JSON.stringify(told) === JSON.stringify(snapshot.status) ? snapshot.status : told;
    if (change === null) return publish({ ready, status });
    if (change.kind === "all") {
      events = [];
      places = new Map();
    }
    for (const row of change.rows) put(row);
    const whole = change.kind === "all" ? { complete: change.complete, perModelSince: change.perModelSince } : {};
    publish({ ready, status, ledger: { events, version: snapshot.ledger.version + 1 }, ...whole });
  }

  return {
    /** Hear the ledger from now on; once per page life. */
    init(): Promise<void> {
      subscribed ??= subscribeLedger((told) => {
        if (told.kind === "ledger") return hear(told);
        for (const listener of [...askListeners]) listener(told);
      }).catch((error: unknown) => {
        log.error("web:usage", `the usage ledger cannot be heard: ${errorMessage(error)}`);
        publish({ ready: true, status: UNHEARD });
      });
      return subscribed;
    },
    getSnapshot: () => snapshot,
    /** The state of the ledger its figures are answered from now, a later one
     * with a higher number; 0 before there is any. */
    getRev: () => rev,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    /** Called with each word to tell the user something. */
    onAsk(listener: (ask: UsageAsk) => void) {
      askListeners.add(listener);
      return () => askListeners.delete(listener);
    },
  };
}

/** The app's one copy of the ledger, on the real channel. The named exports
 * below are its bound verbs — the stable surface the boot, the runtime and
 * the React hook consume. */
const manager = createUsageHistoryManager(usageSubscribe);

export const initUsageHistory = manager.init;
export const getUsageHistorySnapshot = manager.getSnapshot;
export const getUsageRev = manager.getRev;
export const subscribeUsageHistory = manager.subscribe;
export const onUsageAsk = manager.onAsk;
