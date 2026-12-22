import type { UsageRow } from "../domain/usage/history/event";
import { localDayNumber, type LocalDayNumber } from "../domain/usage/time";
import type { UsageHistorySnapshot } from "./usageHistoryManager";
import type { PaneUsageSnapshot } from "./paneUsage";

/**
 * THE one home of "on which days was the reader actually here" — the question
 * behind the streak chip, and the only place that decides what counts as
 * evidence.
 *
 * Activity has TWO witnesses and they have different lifetimes:
 *
 * - the LEDGER, which is durable but LATE. The first report of a session
 *   seeds a baseline and appends nothing (so a resumed session's inherited
 *   counters are not counted twice), and codex's opening `turn_context`
 *   carries a model with no tokens at all — so nothing reaches the file
 *   until a turn actually spends. That gap is a whole first turn, which is
 *   why the count used to sit on yesterday's number while the user was
 *   plainly working.
 * - a LIVE REPORT, which is immediate but TRANSIENT. It is emitted from an
 *   agent's own answer, so it means the same thing the ledger means, only
 *   sooner — but it lives in `usage.panes`, and that map is emptied by
 *   `clearPane` on a session generation change (`/clear`, `/new`), by a pane
 *   restart, by a close, and by every app restart.
 *
 * Reading the two straight off their stores — which the chip did — makes the
 * count a function of PANE MEMBERSHIP: it went up when a pane arrived and
 * DOWN when one left, so typing `/clear` could drop the streak by a day, or
 * unmount the chip entirely, with nothing the user did being undone. A day
 * that has been witnessed stays witnessed. This store is monotone: days only
 * ever go in.
 *
 * It also keeps exactly ONE instant per day. That is what makes the
 * downstream memo cheap: `activeAt` changes identity only when a NEW day
 * appears — roughly once a day — instead of on every bridge report, so the
 * never-pruned ledger (69k events and counting) is scanned once per append
 * here rather than once per report in a component.
 *
 * Not persisted, deliberately. Across an app restart the ledger is the only
 * witness left, so a day whose activity never became spend is forgotten —
 * which is the honest answer, because at that point nothing durable ever saw
 * it. It heals on the first spend.
 */

export interface ActivityWitnessSnapshot {
  /** One instant per calendar day the reader was active, in insertion order.
   * Stable identity between changes — the `useSyncExternalStore` contract,
   * and what keeps the streak recompute off the hot path. */
  activeAt: readonly number[];
  /** The newest instant any witness has claimed. Feeds the wall clock's
   * `atLeast`, so a report that outran the 30 s tick is not discarded by the
   * streak's own `at > now` guard — the reason the ledger already floors it. */
  latestAt: number;
}

export interface ActivityWitness {
  getSnapshot(): ActivityWitnessSnapshot;
  subscribe(listener: () => void): () => void;
  dispose(): void;
}

export interface ActivityWitnessDeps {
  history: {
    getSnapshot(): UsageHistorySnapshot;
    subscribe(listener: () => void): () => void;
  };
  usage: {
    getSnapshot(): PaneUsageSnapshot;
    subscribe(listener: () => void): () => void;
  };
}

export function createActivityWitness(
  deps: ActivityWitnessDeps,
): ActivityWitness {
  /** Day → the EARLIEST instant that proves it. One entry per day, so the
   * exported array is short and its identity is quiet.
   *
   * Earliest, not first-admitted, and that is a correctness rule rather
   * than a preference. `currentStreakDays` drops an instant that is ahead
   * of the clock — a skewed row in the never-pruned ledger must not open a
   * day nobody has lived yet — and it can only see the one instant kept
   * here. Keeping whichever arrived first let a single future-stamped row
   * SHADOW its whole calendar day: the honest work of that day, ledger and
   * live report alike, never reached the filter, and the chip dropped a day
   * or unmounted while the user was working. Keeping the minimum makes the
   * day-level filter exactly equivalent to the per-instant one — a day
   * survives iff its earliest instant does — which is the property the
   * per-instant version had for free.
   */
  const earliestOfDay = new Map<LocalDayNumber, number>();
  let activeAt: readonly number[] = [];
  let latestAt = 0;
  let snapshot: ActivityWitnessSnapshot = { activeAt, latestAt };
  const listeners = new Set<() => void>();
  /** Each row as it was admitted: the ledger puts a row that grew in the
   * place of its earlier self. Only changed rows are admitted — telling a
   * row's day is the dear part. */
  const admitted: UsageRow[] = [];
  let disposed = false;

  function emit(): void {
    snapshot = { activeAt, latestAt };
    for (const listener of [...listeners]) listener();
  }

  /** Record one instant. Returns whether anything actually changed — a
   * later report on a day already witnessed only moves the clock floor. */
  function admit(at: number): boolean {
    if (!Number.isFinite(at) || at <= 0) return false;
    let changed = false;
    if (at > latestAt) {
      latestAt = at;
      changed = true;
    }
    const day = localDayNumber(at);
    const earliest = earliestOfDay.get(day);
    if (earliest === undefined || at < earliest) {
      earliestOfDay.set(day, at);
      activeAt = [...earliestOfDay.values()];
      changed = true;
    }
    return changed;
  }

  function foldHistory(): void {
    if (disposed) return;
    const { ready, ledger } = deps.history.getSnapshot();
    const { events } = ledger;
    if (!ready) return;
    // Of a ledger told anew every row is another one, and is admitted again;
    // nothing is taken back: a day that was witnessed stays witnessed.
    let changed = false;
    for (let index = 0; index < events.length; index += 1) {
      if (events[index] === admitted[index]) continue;
      admitted[index] = events[index];
      changed = admit(events[index].occurredAt) || changed;
    }
    admitted.length = events.length;
    if (changed) emit();
  }

  function foldUsage(): void {
    if (disposed) return;
    let changed = false;
    for (const pane of deps.usage.getSnapshot().panes.values()) {
      changed = admit(pane.reportedAt) || changed;
    }
    if (changed) emit();
  }

  const unsubscribeHistory = deps.history.subscribe(foldHistory);
  const unsubscribeUsage = deps.usage.subscribe(foldUsage);
  // Whatever both stores already hold — a witness constructed after either
  // has published must not start blind.
  foldHistory();
  foldUsage();

  return {
    getSnapshot: () => snapshot,
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    dispose() {
      disposed = true;
      unsubscribeHistory();
      unsubscribeUsage();
      listeners.clear();
    },
  };
}
