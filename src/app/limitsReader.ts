import { errorMessage, type AgentUsage } from "@keepdeck/plugin-api";
import { paneHasProcess } from "../domain/deck";
import type { AccountReport } from "../ipc/generated/limits/AccountReport";
import type { limitsAgentRuns, limitsPageHidden, limitsReadEnded, limitsSource } from "../ipc/limits";
import { log } from "../ipc/log";
import type { LimitsFeed } from "./limitsFeed";
import type { UsageLane, UsageLaneContext } from "./usageChannelSource";
import { usageSourceTimestamp } from "./usageProvenance";

type LimitsSource = NonNullable<AgentUsage["limits"]>;

/** The limits' doors this lane goes through. */
export interface LimitsReaderDoors {
  feed: Pick<LimitsFeed, "start" | "onAsk">;
  source: typeof limitsSource;
  runs: typeof limitsAgentRuns;
  hidden: typeof limitsPageHidden;
  readEnded: typeof limitsReadEnded;
}

/** How an agent's last read went: it gave an account, it threw, or what it
 * gave is no account. */
type Went = "read" | "failed" | "unreadable";

/**
 * Reads an agent's limits when asked, once per ask, and tells what decides
 * when to ask: which agents declare a source, which run, and whether the page
 * is hidden. When to read, how long to wait and whether to try again is
 * decided where the limits are kept.
 */
export function createLimitsReaderLane(
  { deck, declarations }: Pick<UsageLaneContext, "deck" | "declarations">,
  doors: LimitsReaderDoors,
): UsageLane {
  let disposed = false;
  /** The sources told of, by agent. */
  const told = new Map<string, LimitsSource>();
  /** The agents told to be running. */
  let running: ReadonlySet<string> = new Set();
  const went = new Map<string, Went>();

  const tell = (what: string, sent: Promise<void>): void => {
    void sent.catch((error: unknown) => log.warn("web:limits", `${what} was not told: ${errorMessage(error)}`));
  };

  const tellSources = (): void => {
    const declared = declarations.current();
    for (const agent of [...told.keys()]) {
      if (declared.get(agent)?.limits) continue;
      told.delete(agent);
      tell(`${agent} has no source of limits`, doors.source(agent, false));
    }
    for (const [agent, { limits }] of declared) {
      if (!limits || told.get(agent) === limits) continue;
      told.set(agent, limits);
      tell(`${agent}'s source of limits`, doors.source(agent, true));
    }
  };

  const tellRuns = (): void => {
    const now = new Set(
      deck
        .getSnapshot()
        .workspaces.flatMap((workspace) => workspace.panes.filter((pane) => paneHasProcess(workspace, pane)).map((pane) => pane.agentType)),
    );
    for (const agent of running) if (!now.has(agent)) tell(`${agent} stopped`, doors.runs(agent, false));
    for (const agent of now) if (!running.has(agent)) tell(`${agent} runs`, doors.runs(agent, true));
    running = now;
  };

  const tellHidden = (): void => tell("whether the page is hidden", doors.hidden(document.hidden));

  /** Say it once when an agent's reads stop working and once when they work
   * again: they come every minute, and a line for each would bury the log. */
  const note = (agent: string, now: Went, why: string): void => {
    const before = went.get(agent) ?? "read";
    went.set(agent, now);
    if (now === before) return;
    log.info("web:limits", now === "read" ? `${agent}'s limits are read again` : `${agent}'s limits cannot be read: ${why}`);
  };

  const read = async (agent: string): Promise<AccountReport | null> => {
    const source = declarations.current().get(agent)?.limits;
    if (!source) return null;
    const askedAt = Date.now();
    try {
      const answer = await source.read();
      const account = source.normalize(answer.body, usageSourceTimestamp(answer.sourceAt, Date.now()) ?? askedAt);
      note(agent, account ? "read" : "unreadable", "the answer is no account");
      return account;
    } catch (error) {
      note(agent, "failed", errorMessage(error));
      return null;
    }
  };

  const stopAsks = doors.feed.onAsk((ask) => {
    if (ask.kind !== "read") return;
    void read(ask.agent).then((account) => {
      if (!disposed) tell(`what the read of ${ask.agent}'s limits gave`, doors.readEnded(ask.attempt, account));
    });
  });

  const stops: (() => void)[] = [stopAsks];
  // Once the limits are heard: what is told before that is forgotten. That
  // the page is hidden goes first, or a hidden page would read once.
  void doors.feed.start().then(() => {
    if (disposed) return;
    tellHidden();
    tellSources();
    tellRuns();
    document.addEventListener("visibilitychange", tellHidden);
    stops.push(
      () => document.removeEventListener("visibilitychange", tellHidden),
      declarations.subscribe(tellSources),
      deck.subscribe(tellRuns),
    );
  });

  return {
    dispose() {
      if (disposed) return;
      disposed = true;
      for (const stop of stops) stop();
    },
  };
}
