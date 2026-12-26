import { useSyncExternalStore } from "react";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import { useContributions, useInstalledPlugins } from "../plugins";
import { sessionOwners, type SessionOwner } from "../presentation/historyStorageView";
import { paneSessions } from "./ptyManager";
import { useRuntimePart } from "./runtimeContext";
import { titleAgentOf } from "./titleAgent";

/** How to name sessions' owners from the deck, the panes' sessions, the
 * plugins' terminals and the catalogs as they stand at this render: every
 * source is indexed once for all the sessions it then names. Agents come from
 * their registry, as a name needs no look for what is installed. */
export function useSessionOwners(): (session: SessionId) => SessionOwner {
  const deckStore = useRuntimePart("deckStore");
  const plugins = useRuntimePart("plugins");
  const { workspaces } = useSyncExternalStore(deckStore.subscribe, deckStore.getSnapshot);
  const installed = useInstalledPlugins(plugins.pluginHost);
  const agents = useContributions(plugins.pluginRegistries.agents);
  return sessionOwners({
    paneSessions: paneSessions(),
    pluginOf: plugins.pluginTerminalOwner,
    workspaces,
    agents: agents.map(({ entry }) => titleAgentOf(entry)),
    plugins: installed.map((plugin) => ({ id: plugin.manifest.id, name: plugin.manifest.name })),
  });
}
