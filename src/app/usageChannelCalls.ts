import { errorMessage, type UsageCall } from "@keepdeck/plugin-api";
import { findWorkspaceOfPane } from "../domain/deck";
import { usagePlace } from "../domain/usage/history/capture";
import { log } from "../ipc/log";
import type { usageBookCalls, usageBound } from "../ipc/usageLedger";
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

export function createUsageCallsLane({ deck, bindings }: Pick<UsageLaneContext, "deck" | "bindings">, ledger: UsageLedgerDoors): UsageCallsLane {
  const seatOf = (paneId: string) => {
    const workspace = findWorkspaceOfPane(deck.getSnapshot().workspaces, paneId);
    const pane = workspace?.panes.find((candidate) => candidate.id === paneId);
    return workspace && pane ? { workspace, pane } : null;
  };
  const notTold = (paneId: string, what: string) => (error: unknown) => {
    log.warn("web:usage", `${what} of ${paneId} did not reach the usage ledger: ${errorMessage(error)}`);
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
      if (!seat || calls.length === 0) return;
      const report = {
        agent: seat.pane.agentType,
        named: named ?? null,
        held: seat.pane.session?.id ?? null,
        place: usagePlace(seat.workspace, seat.pane),
        at: Date.now(),
        calls: [...calls],
      };
      void ledger.book(report).catch(notTold(paneId, "calls"));
    },
    dispose: unsubscribe,
  };
}
