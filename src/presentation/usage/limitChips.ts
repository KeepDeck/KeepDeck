import { AGENT_FEATURE, hasAgentFeature, type AgentInfo } from "../../domain/agents";
import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import { reportedAgents, type ReportedAgent } from "./limitWindows";

/** An agent with a chip in the top bar. */
export interface LimitChip {
  agent: AgentInfo;
  /** How its limits stand; undefined before its first report. */
  limits: ReportedAgent | undefined;
}

/** The agents with a chip, in the catalog's order, which keeps the row
 * stable: every one that can tell its account's limits and has a pane, at
 * once, and every one whose limits were reported — so the bar is full after
 * a restart. An account billed by use has no limits, and no chip for them. */
export function limitChips(
  agents: readonly AgentInfo[],
  /** The agents with a pane in the deck. */
  live: ReadonlySet<string>,
  standing: LimitsStanding | null,
): LimitChip[] {
  const reported = new Map(reportedAgents(standing).map((limits) => [limits.agent, limits]));
  return agents.flatMap((agent) => {
    const limits = reported.get(agent.id);
    const awaited = hasAgentFeature(agent.features, AGENT_FEATURE.accountUsage) && agent.usageAvailable === true && live.has(agent.id);
    return awaited || limits !== undefined ? [{ agent, limits }] : [];
  });
}
