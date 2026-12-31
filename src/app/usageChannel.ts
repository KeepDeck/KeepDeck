import type {
  AgentContribution,
  AgentUsage,
} from "@keepdeck/plugin-api";
import type { DeckStore } from "./deckStore";
import { limitsAgentRuns, limitsPageHidden, limitsReadEnded, limitsSource } from "../ipc/limits";
import { usageBookCalls, usageBound, usageReported } from "../ipc/usageBooking";
import { createUsageCallsLane } from "./usageChannelCalls";
import type { LimitsFeed } from "./limitsFeed";
import type { LimitsIntake } from "./limitsIntake";
import { createLimitsReaderLane } from "./limitsReader";
import type { PaneModels } from "./paneModels";
import type { PaneUsageStore } from "./paneUsage";
import { createUsageMaintenanceLane } from "./usageChannelMaintenance";
import type { PaneAttribution } from "./paneAttribution";
import { createReportTimes } from "./reportTimes";
import type { SessionBinding } from "./sessionBinding";
import { createAgentReportsLane, type AgentReportRoutes } from "./usageChannelReports";
import type {
  UsageDeclarations,
  UsageLane,
} from "./usageChannelSource";
import { createUsageTailsLane } from "./usageChannelTails";

export interface UsageChannel {
  dispose(): void;
}

/** The agents registry as the channel reads it: each agent's usage
 * declaration, the tail and companion it names, and when the set changes.
 * The contribution registry is one; a test's list of declarations is
 * another, with nothing else to fake. */
export interface UsageDeclarationsPort {
  list(): readonly {
    readonly entry: Pick<AgentContribution, "id" | "usage" | "model" | "status" | "companion">;
  }[];
  subscribe(listener: () => void): () => void;
}

/** App-lifetime composition of all declared usage ingestion lanes. */
export function createUsageChannel(
  deck: DeckStore,
  agents: UsageDeclarationsPort,
  usage: PaneUsageStore,
  models: PaneModels,
  attribution: PaneAttribution,
  bindings: SessionBinding,
  limits: { feed: LimitsFeed; intake: LimitsIntake },
  measured?: AgentReportRoutes["measured"],
): UsageChannel {
  const declarationListeners = new Set<() => void>();
  let usageByAgent = readDeclarations();
  let normalizerDisposers: (() => void)[] = [];
  let disposed = false;

  function readDeclarations(): ReadonlyMap<string, AgentUsage> {
    const declarations = new Map<string, AgentUsage>();
    for (const { entry } of agents.list()) {
      if (entry.usage) declarations.set(entry.id, entry.usage);
    }
    return declarations;
  }

  const declarations: UsageDeclarations = {
    current: () => usageByAgent,
    subscribe(listener) {
      declarationListeners.add(listener);
      return () => declarationListeners.delete(listener);
    },
  };

  const registerNormalizers = () => {
    for (const unregister of normalizerDisposers) unregister();
    normalizerDisposers = [...usageByAgent].map(([agentId, declared]) =>
      usage.registerNormalizer(agentId, declared.normalize),
    );
  };

  const contributionsChanged = () => {
    if (disposed) return;
    usageByAgent = readDeclarations();
    registerNormalizers();
    for (const listener of [...declarationListeners]) listener();
  };

  registerNormalizers();
  /** Read at ARM time rather than cached: a plugin can be toggled between a
   * pane starting and its session binding landing, and a stale answer would
   * arm a follower for a dialect that is no longer there. */
  const tailOf = (agentId: string) =>
    agents.list().find(({ entry }) => entry.id === agentId)?.entry.status?.tail;
  const companionOf = (agentId: string) =>
    agents.list().find(({ entry }) => entry.id === agentId)?.entry.companion;
  const modelOf = (agentId: string) =>
    agents.list().find(({ entry }) => entry.id === agentId)?.entry.model;
  const context = {
    deck,
    declarations,
    usage,
    limits: limits.intake,
    attribution,
    bindings,
    tailOf,
    companionOf,
  };
  const calls = createUsageCallsLane(context, { bound: usageBound, book: usageBookCalls });
  const tails = createUsageTailsLane(context);
  const reportTimes = createReportTimes(usageReported);
  const lanes: UsageLane[] = [
    calls,
    tails,
    createAgentReportsLane(context, models, { book: calls.book, link: tails.link, heard: reportTimes.heard, restored: tails.replay, modelOf, measured }),
    reportTimes,
    createLimitsReaderLane(context, {
      feed: limits.feed,
      source: limitsSource,
      runs: limitsAgentRuns,
      hidden: limitsPageHidden,
      readEnded: limitsReadEnded,
    }),
    createUsageMaintenanceLane(context, models),
  ];
  const unsubscribeAgents = agents.subscribe(contributionsChanged);
  const unsubscribeBindings = bindings.subscribe(models.bound);

  return {
    dispose() {
      if (disposed) return;
      disposed = true;
      unsubscribeAgents();
      unsubscribeBindings();
      for (const lane of lanes) lane.dispose();
      for (const unregister of normalizerDisposers) unregister();
      normalizerDisposers = [];
      declarationListeners.clear();
    },
  };
}
