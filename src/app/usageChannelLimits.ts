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
 * broken. Bounded: an agent whose reads keep failing is asked once a poll. */
export const LIMITS_RETRY_MS = [5_000, 15_000, 30_000] as const;

type LimitsRequest = () => Promise<void>;

interface RequestLane {
  running: boolean;
  queued: LimitsRequest | null;
}

function enqueueLatest(
  lanes: Map<string, RequestLane>,
  provider: string,
  request: LimitsRequest,
): void {
  const lane = lanes.get(provider) ?? { running: false, queued: null };
  lanes.set(provider, lane);
  lane.queued = request;
  if (lane.running) return;

  const drain = () => {
    const next = lane.queued;
    if (!next) {
      lane.running = false;
      lanes.delete(provider);
      return;
    }
    lane.running = true;
    lane.queued = null;
    void next().catch(() => {}).finally(drain);
  };
  drain();
}

/** Declared account-limit boot reads and live-pane polling. */
export function createUsageLimitsLane({
  deck,
  declarations,
  usage,
}: UsageLaneContext): UsageLane {
  let disposed = false;
  let polledKey = "";
  let polledAgents = new Set<string>();
  const booted = new Set<string>();
  /** The agents whose last read came back and did not normalize. */
  const unread = new Set<string>();
  /** The agents whose last read failed outright. */
  const failing = new Set<string>();
  /** Per live agent: its retries after failed reads so far, and the one
   * pending. */
  const retries = new Map<string, { attempts: number; timer: ReturnType<typeof setTimeout> | null }>();

  const clearRetry = (agentId: string) => {
    const retry = retries.get(agentId);
    if (retry?.timer) clearTimeout(retry.timer);
    retries.delete(agentId);
  };

  const retrySoon = (agentId: string) => {
    const retry = retries.get(agentId) ?? { attempts: 0, timer: null };
    const delay = LIMITS_RETRY_MS[retry.attempts];
    if (delay === undefined || retry.timer !== null) return;
    retries.set(agentId, {
      attempts: retry.attempts + 1,
      timer: setTimeout(() => {
        const pending = retries.get(agentId);
        if (pending) pending.timer = null;
        tick(agentId);
      }, delay),
    });
  };
  const requestLanes = new Map<string, RequestLane>();
  let timers: ReturnType<typeof setInterval>[] = [];

  const requestLimits = (
    agentId: string,
    phase: "boot fetch" | "poll",
    visibleLiveOnly: boolean,
  ) => {
    enqueueLatest(requestLanes, agentId, async () => {
      if (disposed) return;
      if (
        visibleLiveOnly &&
        (document.hidden || !polledAgents.has(agentId))
      ) {
        return;
      }
      const limits = declarations.current().get(agentId)?.limits;
      if (!limits) return;
      const requestedAt = Date.now();
      try {
        const read = await limits.read();
        if (
          disposed ||
          declarations.current().get(agentId)?.limits !== limits
        ) {
          return;
        }
        clearRetry(agentId);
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
      } catch (error) {
        // Said once when reads start failing — the release log is where a
        // stale chip gets explained — and tried again soon while the agent
        // is live ([`LIMITS_RETRY_MS`]).
        if (!failing.has(agentId)) {
          failing.add(agentId);
          log.info("web:usage", `${agentId} limits ${phase} failed: ${error}`);
        } else {
          log.debug("web:usage", `${agentId} limits ${phase} failed: ${error}`);
        }
        if (visibleLiveOnly && !disposed && polledAgents.has(agentId)) retrySoon(agentId);
      }
    });
  };

  const tick = (agentId: string) => {
    if (document.hidden) return;
    requestLimits(agentId, "poll", true);
  };

  const resetPolling = (nextKey: string) => {
    for (const timer of timers) globalThis.clearInterval(timer);
    timers = [];
    for (const agentId of [...retries.keys()]) clearRetry(agentId);
    polledKey = nextKey;
    if (!nextKey) return;
    for (const agentId of nextKey.split("\n")) {
      tick(agentId);
      timers.push(
        globalThis.setInterval(
          () => tick(agentId),
          LIMITS_POLL_MS,
        ),
      );
    }
  };

  const reconcile = () => {
    if (disposed) return;
    const usage = declarations.current();
    const declared = [...usage]
      .filter(([, declaration]) => declaration.limits)
      .map(([agentId]) => agentId)
      .sort();
    const workspaces = deck.getSnapshot().workspaces;
    const nextPolled = declared.filter((agentId) =>
      workspaces.some((workspace) =>
        workspace.panes.some(
          (pane) =>
            pane.agentType === agentId && paneHasProcess(workspace, pane),
        ),
      ),
    );
    polledAgents = new Set(nextPolled);

    for (const agentId of declared) {
      if (booted.has(agentId)) continue;
      booted.add(agentId);
      if (!polledAgents.has(agentId)) {
        requestLimits(agentId, "boot fetch", false);
      }
    }

    const nextKey = nextPolled.join("\n");
    if (nextKey !== polledKey) resetPolling(nextKey);
  };

  const onVisible = () => {
    if (document.hidden) return;
    for (const agentId of polledAgents) tick(agentId);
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
      for (const timer of timers) globalThis.clearInterval(timer);
      timers = [];
      for (const agentId of [...retries.keys()]) clearRetry(agentId);
      for (const lane of requestLanes.values()) lane.queued = null;
    },
  };
}
