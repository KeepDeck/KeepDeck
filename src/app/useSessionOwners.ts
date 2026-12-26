import { useSyncExternalStore } from "react";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import { useInstalledPlugins } from "../plugins";
import { sessionOwners, type SessionOwner } from "../presentation/historyStorageView";
import { paneSessions } from "./ptyManager";
import { useAgents } from "./useAgents";
import { useRuntimePart } from "./runtimeContext";

/** How to name sessions' owners from the deck, the panes' sessions, the
 * plugins' terminals and the catalogs as they stand at this render. Nothing
 * is read until it is called: a hidden view never pays for it, and one call
 * indexes every source once for all the sessions it then names. */
export function useSessionOwners(): () => (session: SessionId) => SessionOwner {
  const deckStore = useRuntimePart("deckStore");
  const plugins = useRuntimePart("plugins");
  const { workspaces } = useSyncExternalStore(deckStore.subscribe, deckStore.getSnapshot);
  const installed = useInstalledPlugins(plugins.pluginHost);
  const { agents } = useAgents();
  return () =>
    sessionOwners({
      paneSessions: paneSessions(),
      pluginOf: plugins.pluginTerminalOwner,
      workspaces,
      agents,
      plugins: installed.map((plugin) => ({ id: plugin.manifest.id, name: plugin.manifest.name })),
    });
}
