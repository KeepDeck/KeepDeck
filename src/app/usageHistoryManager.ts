import { errorMessage } from "@keepdeck/plugin-api";
import type { UsageRow } from "../domain/usage/history/event";
import type { UsageLedger } from "../domain/usage/history/ledger";
import type { LedgerStatus } from "../ipc/generated/usage/LedgerStatus";
import { log } from "../ipc/log";
import { usageSubscribe, type UsageLedgerTold } from "../ipc/usageLedger";

export interface UsageHistorySnapshot {
  /** There is something to show: the rows, or why there are none. */
  ready: boolean;
  /** The rows, and the view a derived value is keyed on (see
   * {@link UsageLedger}): a new view per change of the rows, never an array
   * copy. */
  ledger: UsageLedger;
  /** How the ledger stands; null until it said. */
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
export type SubscribeUsage = (onTold: (told: UsageLedgerTold) => void) => Promise<void>;

/** The ledger as it stands for a page that cannot hear it. */
const UNHEARD: LedgerStatus = { loading: true, trouble: { code: "stopped" }, limited: null, delayed: 0, heldBack: 0 };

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
  let subscribed: Promise<void> | null = null;
  const listeners = new Set<() => void>();

  function publish(next: Partial<UsageHistorySnapshot>): void {
    snapshot = { ...snapshot, ...next };
    for (const listener of [...listeners]) listener();
  }

  function put(row: UsageRow): void {
    const at = places.get(row.eventId) ?? events.length;
    places.set(row.eventId, at);
    events[at] = row;
  }

  function hear({ status, change }: UsageLedgerTold): void {
    const ready = snapshot.ready || change !== null || status.trouble !== null;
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
      subscribed ??= subscribeLedger(hear).catch((error: unknown) => {
        log.error("web:usage", `the usage ledger cannot be heard: ${errorMessage(error)}`);
        publish({ ready: true, status: UNHEARD });
      });
      return subscribed;
    },
    getSnapshot: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

/** The app's one copy of the ledger, on the real channel. The named exports
 * below are its bound verbs — the stable surface the boot, the runtime and
 * the React hook consume. */
const manager = createUsageHistoryManager(usageSubscribe);

export const initUsageHistory = manager.init;
export const getUsageHistorySnapshot = manager.getSnapshot;
export const subscribeUsageHistory = manager.subscribe;
