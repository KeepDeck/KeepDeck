import { errorMessage, type UsageCall } from "@keepdeck/plugin-api";
import { findWorkspaceOfPane } from "../domain/deck";
import { usagePlace } from "../domain/usage/history/capture";
import { log } from "../ipc/log";
import type { CallReport } from "../ipc/generated/usage/CallReport";
import type { usageBookCalls, usageBound } from "../ipc/usageBooking";
import type { UsageLane, UsageLaneContext } from "./usageChannelSource";

/**
 * What the usage ledger is told of the panes: the sessions the deck accepts
 * for them, and the calls their agents reported.
 *
 * Whether a call is the deck's is decided before it reaches here, by the
 * checks the whole deck shares: it arrives only through the verified report
 * lane. Which session it belongs to, whether it is booked already and when it
 * is written are the ledger's to decide. This adds what only the deck knows:
 * where the pane is, and the session it holds as the calls arrive.
 */
export interface UsageCallsLane extends UsageLane {
  /** Hand over the calls of a verified report of `paneId`, which named the
   * session they are of or did not. */
  book(paneId: string, calls: readonly UsageCall[], named?: string): void;
}

/** The ledger's doors, as this lane uses them. */
export interface UsageLedgerDoors {
  bound: typeof usageBound;
  book: typeof usageBookCalls;
}

/** How long calls wait to go in one message: a file read again is a report
 * for each call, and a message for each would keep the window busy. Which
 * calls are decided together is the ledger's own rule. */
const MESSAGE_EVERY_MS = 250;

export function createUsageCallsLane({ deck, bindings }: Pick<UsageLaneContext, "deck" | "bindings">, ledger: UsageLedgerDoors): UsageCallsLane {
  const seatOf = (paneId: string) => {
    const workspace = findWorkspaceOfPane(deck.getSnapshot().workspaces, paneId);
    const pane = workspace?.panes.find((candidate) => candidate.id === paneId);
    return workspace && pane ? { workspace, pane } : null;
  };
  const notTold = (paneId: string, what: string) => (error: unknown) => {
    log.warn("web:usage", `${what} of ${paneId} did not reach the usage ledger: ${errorMessage(error)}`);
  };

  let disposed = false;
  /** What came since the last message, in the order it came. */
  let waiting: CallReport[] = [];
  /** The last of them of each pane. */
  const newest = new Map<string, CallReport>();
  let timer: ReturnType<typeof setTimeout> | null = null;
  let underway = false;

  const later = () => {
    if (!underway && waiting.length > 0) timer ??= setTimeout(send, MESSAGE_EVERY_MS);
  };
  const send = () => {
    timer = null;
    if (waiting.length === 0) return;
    const reports = waiting;
    waiting = [];
    newest.clear();
    underway = true;
    const panes = [...new Set(reports.map((report) => report.place.paneId))].join(", ");
    void ledger
      .book(reports)
      .catch(notTold(panes, "calls"))
      .finally(() => {
        underway = false;
        later();
      });
  };

  const unsubscribe = bindings.subscribe(({ paneId, sessionId }) => {
    const seat = seatOf(paneId);
    if (seat) void ledger.bound(seat.pane.agentType, sessionId, Date.now()).catch(notTold(paneId, "a session"));
  });

  return {
    book(paneId, calls, named) {
      // A pane that left the deck is nowhere: its calls stay in its agent's
      // file.
      const seat = seatOf(paneId);
      if (disposed || !seat || calls.length === 0) return;
      const of = { named: named ?? null, held: seat.pane.session?.id ?? null };
      const last = newest.get(paneId);
      if (last && last.named === of.named && last.held === of.held) {
        last.calls.push(...calls);
        return;
      }
      const report = { agent: seat.pane.agentType, ...of, place: usagePlace(seat.workspace, seat.pane, deck.titleAgents()), at: Date.now(), calls: [...calls] };
      waiting.push(report);
      newest.set(paneId, report);
      later();
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      unsubscribe();
      if (timer) clearTimeout(timer);
      send();
    },
  };
}
