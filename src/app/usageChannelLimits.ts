import { paneHasProcess } from "../domain/deck";
import { log } from "../ipc/log";
import { usageSourceTimestamp } from "./usageProvenance";
import type { UsageLane, UsageLaneContext } from "./usageChannelSource";

export const LIMITS_POLL_MS = 60_000;

/** How soon a live agent's failed read is tried again, attempt by attempt,
 * before the regular poll takes over. An agent that has just started often
 * cannot answer yet — kimi signs its usages read with a token it refreshes
 * only once it runs, so the read at its start meets the expired one — and a
 * whole poll interval of "read hours ago" right after a start reads as
 * broken. Bounded, per agent run: an agent whose reads keep failing is asked
 * once a poll until it answers or starts anew. */
export const LIMITS_RETRY_MS = [5_000, 15_000, 30_000] as const;

/** How a read went, for the poller that asked: `fresh` — another read
 * answered less than a poll ago, so this one was not sent; `skipped` — the
 * page is hidden or the source is gone, so nothing was asked; `superseded` —
 * the source changed while the read was out, so its answer was dropped. */
type ReadOutcome = "answered" | "failed" | "fresh" | "skipped" | "superseded";

/** One live agent's polling, from its first live pane to its last: the
 * pending read, whether a read is out, and the retries after failed reads
 * spent so far. The agent started anew is a new poller, with no retries
 * spent; another agent's start changes nothing here. */
interface Poller {
  timer: ReturnType<typeof setTimeout> | null;
  reading: boolean;
  retries: number;
}

/** Declared account-limit boot reads and live-pane polling. */
export function createUsageLimitsLane({
  deck,
  declarations,
  usage,
}: UsageLaneContext): UsageLane {
  let disposed = false;
  const pollers = new Map<string, Poller>();
  const booted = new Set<string>();
  /** When each agent's last answered read was asked. A read within a poll
   * of it is not sent: the boot read, a start and the poll ask the same
   * question, and one answer serves them all. */
  const answeredAt = new Map<string, number>();
  /** The agents whose last read came back and did not normalize. */
  const unread = new Set<string>();
  /** The agents whose last read failed outright. */
  const failing = new Set<string>();
  /** Each agent's reads go one at a time: one asked while another is out
   * waits for it, then finds it `fresh` if it answered. */
  const turns = new Map<string, Promise<void>>();

  const inTurn = (agentId: string, run: () => Promise<ReadOutcome>): Promise<ReadOutcome> => {
    const mine = (turns.get(agentId) ?? Promise.resolve()).then(run);
    const settled = mine.then(
      () => {},
      () => {},
    );
    turns.set(agentId, settled);
    void settled.then(() => {
      if (turns.get(agentId) === settled) turns.delete(agentId);
    });
    return mine;
  };

  /** Reads `agentId`'s limits — for `poller`, only while it is the agent's
   * poller and the page is shown. */
  const readLimits = (agentId: string, phase: "boot fetch" | "poll", poller?: Poller) =>
    inTurn(agentId, async (): Promise<ReadOutcome> => {
      if (disposed) return "skipped";
      if (poller && (pollers.get(agentId) !== poller || document.hidden)) return "skipped";
      const limits = declarations.current().get(agentId)?.limits;
      if (!limits) return "skipped";
      const requestedAt = Date.now();
      if (requestedAt < (answeredAt.get(agentId) ?? -Infinity) + LIMITS_POLL_MS) return "fresh";
      try {
        const read = await limits.read();
        if (
          disposed ||
          declarations.current().get(agentId)?.limits !== limits
        ) {
          return "superseded";
        }
        answeredAt.set(agentId, requestedAt);
        if (failing.delete(agentId)) {
          log.info("web:usage", `${agentId} limits ${phase}: reads again`);
        }
        const sourceAt =
          usageSourceTimestamp(read.sourceAt, Date.now()) ?? requestedAt;
        const account = limits.normalize(read.body, sourceAt);
        // A fetch that THROWS is logged below; a fetch that succeeded and
        // didn't normalize was silent — indistinguishable from "no data
        // yet", which is how codex's unread business-plan quota hid for a
        // whole release cycle. So it is said where a release log sees it,
        // but once when an agent's answer stops normalizing and once when it
        // starts again: this lane polls every live agent each minute, and a
        // line per poll would bury the log.
        if (account) {
          usage.setAccount(agentId, account);
          if (unread.delete(agentId)) {
            log.info("web:usage", `${agentId} limits ${phase}: the response normalizes again`);
          }
        } else if (!unread.has(agentId)) {
          unread.add(agentId);
          log.info(
            "web:usage",
            `${agentId} limits ${phase}: response did not normalize — no account claim recorded until it does`,
          );
        }
        return "answered";
      } catch (error) {
        // Said once when reads start failing — the release log is where a
        // stale chip gets explained.
        if (!failing.has(agentId)) {
          failing.add(agentId);
          log.info("web:usage", `${agentId} limits ${phase} failed: ${error}`);
        } else {
          log.debug("web:usage", `${agentId} limits ${phase} failed: ${error}`);
        }
        return "failed";
      }
    });

  /** When a poller reads next after `outcome`, in ms; null — not until the
   * page is shown again. */
  const nextReadIn = (agentId: string, poller: Poller, outcome: ReadOutcome): number | null => {
    switch (outcome) {
      case "answered":
        poller.retries = 0;
        return LIMITS_POLL_MS;
      case "failed": {
        const retry = LIMITS_RETRY_MS[poller.retries];
        if (retry === undefined) return LIMITS_POLL_MS;
        poller.retries += 1;
        return retry;
      }
      case "fresh":
        return (answeredAt.get(agentId) ?? 0) + LIMITS_POLL_MS - Date.now();
      case "superseded":
        return 0;
      case "skipped":
        return null;
    }
  };

  const poll = (agentId: string, poller: Poller) => {
    if (poller.timer !== null) clearTimeout(poller.timer);
    poller.timer = null;
    poller.reading = true;
    void readLimits(agentId, "poll", poller).then((outcome) => {
      poller.reading = false;
      // A stopped poller's read schedules nothing: its successor has its own.
      if (disposed || pollers.get(agentId) !== poller) return;
      const delay = nextReadIn(agentId, poller, outcome);
      if (delay === null) return;
      poller.timer = setTimeout(() => poll(agentId, poller), Math.max(0, delay));
    });
  };

  const stopPolling = (agentId: string) => {
    const poller = pollers.get(agentId);
    if (poller?.timer) clearTimeout(poller.timer);
    pollers.delete(agentId);
  };

  const reconcile = () => {
    if (disposed) return;
    const usage = declarations.current();
    const declared = [...usage]
      .filter(([, declaration]) => declaration.limits)
      .map(([agentId]) => agentId)
      .sort();
    const workspaces = deck.getSnapshot().workspaces;
    const live = new Set(
      declared.filter((agentId) =>
        workspaces.some((workspace) =>
          workspace.panes.some(
            (pane) =>
              pane.agentType === agentId && paneHasProcess(workspace, pane),
          ),
        ),
      ),
    );

    for (const agentId of [...pollers.keys()]) {
      if (!live.has(agentId)) stopPolling(agentId);
    }
    for (const agentId of declared) {
      if (booted.has(agentId)) continue;
      booted.add(agentId);
      if (!live.has(agentId)) void readLimits(agentId, "boot fetch");
    }
    // Only an agent whose own liveness changed starts polling.
    for (const agentId of live) {
      if (pollers.has(agentId)) continue;
      const poller: Poller = { timer: null, reading: false, retries: 0 };
      pollers.set(agentId, poller);
      poll(agentId, poller);
    }
  };

  /** A poller whose read fell due while the page was hidden reads now. */
  const onVisible = () => {
    if (document.hidden) return;
    for (const [agentId, poller] of pollers) {
      if (poller.timer === null && !poller.reading) poll(agentId, poller);
    }
  };

  const unsubscribeDeck = deck.subscribe(reconcile);
  const unsubscribeDeclarations = declarations.subscribe(reconcile);
  document.addEventListener("visibilitychange", onVisible);
  reconcile();

  return {
    dispose() {
      if (disposed) return;
      disposed = true;
      unsubscribeDeck();
      unsubscribeDeclarations();
      document.removeEventListener("visibilitychange", onVisible);
      for (const agentId of [...pollers.keys()]) stopPolling(agentId);
    },
  };
}
