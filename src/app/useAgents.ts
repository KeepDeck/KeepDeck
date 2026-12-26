import { useEffect, useMemo, useState } from "react";
import type {
  AgentContribution,
  AgentContributionSummary,
} from "@keepdeck/plugin-api";
import type { AgentInfo } from "../domain/agents";
import { detectBins, type BinStatus } from "../ipc/agents";
import type { PluginHost } from "../plugins/host/host";
import {
  useContributions,
  useInstalledPlugins,
} from "../plugins/react";
import type { ContributionRegistries } from "../plugins/registries/contributions";
import { useRuntimePart } from "./runtimeContext";
import { titleAgentOf } from "./titleAgent";
import { agentSummary } from "./agentSummary";

/** The plugin side as the catalog reads it: the one bootstrap to join, the
 * installed plugins (for each agent's declared summary), and the agents
 * registered. */
export interface AgentCatalogSource {
  bootstrapPlugins(): Promise<void>;
  pluginHost: Pick<PluginHost, "subscribe" | "getInstalled">;
  pluginRegistries: Pick<ContributionRegistries, "agents">;
}

// Last known per-bin install status. A remount seeds from it so consumers
// never render a "nothing installed" flash while re-detection runs; detection
// re-runs per mount, so a just-installed agent shows up without a restart.
let lastStatus: ReadonlyMap<string, BinStatus> = new Map();

/** The statuses held, with those just found. The SAME map when none of them
 * is news: the catalog is keyed on it, and everything drawn from the catalog
 * would be worked out again for an answer it already shows. */
function withFound(
  held: ReadonlyMap<string, BinStatus>,
  found: readonly BinStatus[],
): ReadonlyMap<string, BinStatus> {
  const news = found.filter(({ bin, installed, path }) => {
    const known = held.get(bin);
    return known?.installed !== installed || known.path !== path;
  });
  return news.length === 0 ? held : new Map([...held, ...news.map((status) => [status.bin, status] as const)]);
}

/**
 * The agent catalog: agents contributed by cli plugins, annotated with
 * install detection. The registry fills as plugins activate — `loading` is
 * plugin bootstrap, not detection, so an empty catalog AFTER boot is an
 * honest empty (every cli plugin disabled), not a fallback moment. Until a
 * bin's status arrives it counts as installed: better to offer an agent that
 * may fail to spawn than to hide one that works.
 */
export function useAgents(): { agents: AgentInfo[]; loading: boolean } {
  return useAgentsFrom(useRuntimePart("plugins"));
}

/** [`useAgents`] over a plugin side the caller names — the hook itself,
 * with the runtime's plugins as the one production source. */
export function useAgentsFrom(
  plugins: AgentCatalogSource,
): { agents: AgentInfo[]; loading: boolean } {
  const { bootstrapPlugins, pluginHost, pluginRegistries } = plugins;
  const contributions = useContributions(pluginRegistries.agents);
  const installed = useInstalledPlugins(pluginHost);
  const [booted, setBooted] = useState(false);
  const [status, setStatus] = useState(lastStatus);

  useEffect(() => {
    let alive = true;
    // Idempotent join on the app's one bootstrap — this hook's effect may well
    // be the one that starts it (it is declared before App's), which is safe:
    // the bootstrap waits for settings itself rather than trusting its callers.
    void bootstrapPlugins().then(() => {
      if (alive) setBooted(true);
    });
    return () => {
      alive = false;
    };
  }, [bootstrapPlugins]);

  const binsKey = useMemo(
    () =>
      [...new Set(contributions.map((c) => c.entry.detect.bin))]
        .sort()
        .join("\n"),
    [contributions],
  );
  useEffect(() => {
    if (!binsKey) return;
    let alive = true;
    void detectBins(binsKey.split("\n")).then((statuses) => {
      lastStatus = withFound(lastStatus, statuses);
      if (alive) setStatus(lastStatus);
    });
    return () => {
      alive = false;
    };
  }, [binsKey]);

  const agents = useMemo(
    () =>
      contributions.map(({ pluginId, entry }) =>
        toAgentInfo(
          entry,
          agentSummary(installed, pluginId, entry),
          status.get(entry.detect.bin),
        ),
      ),
    [contributions, installed, status],
  );
  return { agents, loading: !booted };
}

function toAgentInfo(
  entry: AgentContribution,
  summary: AgentContributionSummary,
  status: BinStatus | undefined,
): AgentInfo {
  return {
    ...titleAgentOf(entry),
    ...(entry.presentation?.failureLabels && { failureLabels: entry.presentation.failureLabels }),
    ...(entry.presentation?.chartColor && { chartColor: entry.presentation.chartColor }),
    icon: entry.icon,
    command: entry.detect.bin,
    features: summary.features,
    usageAvailable: entry.usage !== undefined,
    installed: status?.installed ?? true,
    path: status?.path ?? null,
  };
}


/** Test hook: forget the cached detection. */
export function resetAgentsCache(): void {
  lastStatus = new Map();
}
