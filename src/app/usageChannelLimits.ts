import { paneHasProcess } from "../domain/deck";
import { log } from "../ipc/log";
import { usageSourceTimestamp } from "./usageProvenance";
import type { AgentUsage } from "@keepdeck/plugin-api";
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

type LimitsSource = NonNullable<AgentUsage["limits"]>;

/** How a read went, for the poller that asked: `answered` — the source
 * answered with an account; `failed` — it threw, or what it answered is no
 * account; `fresh` — the source answered less than a poll ago, so this read
 * was not sent; `skipped` — the page is hidden, or the source is gone or
 * was replaced, so nothing was asked or the answer was dropped. */
type ReadOutcome = "answered" | "failed" | "fresh" | "skipped";

/** One live agent's polling of one source, from the agent's first live
 * pane to its last: the pending read, whether a read is out, and the
 * retries after failed reads spent so far. The agent started anew, or its
 * source replaced, is a new poller with no retries spent; another agent's
 * start changes nothing here. */
interface Poller {
  source: LimitsSource;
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
  /** Each agent's last read that gave an account: of which source, asked
   * when. A read of that source within a poll of it is not sent — the boot
   * read, a start and the poll ask the same question, and one answer serves
   * them all. A read that failed, or answered no account, is no answer: the
   * account it would have refreshed is as old as before. */
  const answered = new Map<string, { source: LimitsSource; at: number }>();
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
      const last = answered.get(agentId);
      if (last?.source === limits && requestedAt < last.at + LIMITS_POLL_MS) return "fresh";
      try {
        const read = await limits.read();
        // When the answer came back: the latest the provider can have read
        // it, and the bound on any time the answer claims for itself.
        const arrivedAt = Date.now();
        // An answer to a run that has stopped, or of a source since
        // replaced, is dropped: the agent may have started anew under
        // another login, and the run that replaced it asks for itself.
        if (
          disposed ||
          (poller && pollers.get(agentId) !== poller) ||
          declarations.current().get(agentId)?.limits !== limits
        ) {
          return "skipped";
        }
        const sourceAt =
          usageSourceTimestamp(read.sourceAt, arrivedAt) ?? requestedAt;
        const account = limits.normalize(read.body, sourceAt);
        // A fetch that THROWS is logged below; a fetch that succeeded and
        // didn't normalize was silent — indistinguishable from "no data
        // yet", which is how codex's unread business-plan quota hid for a
        // whole release cycle. So it is said where a release log sees it,
        // but once when an agent's answer stops normalizing and once when it
        // starts again: this lane polls every live agent each minute, and a
        // line per poll would bury the log.
        if (account) {
          usage.setAccount(agentId, account, arrivedAt);
          answered.set(agentId, { source: limits, at: requestedAt });
          if (failing.delete(agentId)) {
            log.info("web:usage", `${agentId} limits ${phase}: reads again`);
          }
          if (unread.delete(agentId)) {
            log.info("web:usage", `${agentId} limits ${phase}: the response normalizes again`);
          }
          return "answered";
        }
        if (!unread.has(agentId)) {
          unread.add(agentId);
          log.info(
            "web:usage",
            `${agentId} limits ${phase}: response did not normalize — no account claim recorded until it does`,
          );
        }
        return "failed";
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
        return (answered.get(agentId)?.at ?? 0) + LIMITS_POLL_MS - Date.now();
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

    // A poller goes with its agent's last live pane, or with its source.
    for (const [agentId, poller] of [...pollers]) {
      if (!live.has(agentId) || usage.get(agentId)?.limits !== poller.source) stopPolling(agentId);
    }
    for (const agentId of declared) {
      if (booted.has(agentId)) continue;
      booted.add(agentId);
      if (!live.has(agentId)) void readLimits(agentId, "boot fetch");
    }
    // Only an agent whose own liveness or source changed starts polling.
    for (const agentId of live) {
      const source = usage.get(agentId)?.limits;
      if (pollers.has(agentId) || !source) continue;
      const poller: Poller = { source, timer: null, reading: false, retries: 0 };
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
