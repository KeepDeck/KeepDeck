import { useSyncExternalStore } from "react";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import { useInstalledPlugins } from "../plugins";
import { sessionOwnerIn, type SessionOwner } from "../presentation/historyStorageView";
import { paneOfSession } from "./ptyManager";
import { useAgents } from "./useAgents";
import { useRuntimePart } from "./runtimeContext";

/** Who each session's terminal is the page's, read from the deck, the panes'
 * sessions, the plugins' terminals and the catalogs as they stand at this
 * render. */
export function useSessionOwners(): (session: SessionId) => SessionOwner {
  const deckStore = useRuntimePart("deckStore");
  const plugins = useRuntimePart("plugins");
  const { workspaces } = useSyncExternalStore(deckStore.subscribe, deckStore.getSnapshot);
  const installed = useInstalledPlugins(plugins.pluginHost);
  const { agents } = useAgents();
  const pluginName = (pluginId: string) =>
    installed.find((plugin) => plugin.manifest.id === pluginId)?.manifest.name ?? pluginId;
  return (session) =>
    sessionOwnerIn(session, {
      paneOf: paneOfSession,
      pluginOf: plugins.pluginTerminalOwner,
      workspaces,
      agents,
      pluginName,
    });
}
