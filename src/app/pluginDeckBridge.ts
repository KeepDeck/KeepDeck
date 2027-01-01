import { findWorkspace, type Workspace } from "../domain/deck";
import { createDeckActions } from "./deckActions";
import type { DeckStore } from "./deckStore";
import type { createPluginManager } from "./pluginManager";

type Plugins = ReturnType<typeof createPluginManager>;
type WorkspaceRef = Pick<Workspace, "id" | "instance">;

/** The plugin side as the bridge meets it: where deck access
 * is wired, and the deck events plugins hear. */
export type PluginDeckSide = Pick<
  Plugins,
  "wireDeckAccess" | "pluginDeckEvents"
>;

export interface PluginDeckBridge {
  dispose(): void;
}

/** Workspace lifetimes present before and gone now. */
export function closedWorkspaces(
  previous: readonly WorkspaceRef[],
  current: readonly WorkspaceRef[],
): WorkspaceRef[] {
  const now = new Set(current.map((workspace) => workspace.instance));
  return previous.filter((workspace) => !now.has(workspace.instance));
}

/** App-owned bridge between the deck store and plugin storage/UI/events. */
export function createPluginDeckBridge(
  deck: DeckStore,
  plugins: PluginDeckSide,
): PluginDeckBridge {
  const actions = createDeckActions(deck);
  let disposed = false;
  let previousWorkspaces: WorkspaceRef[] = [];
  let previousWorkspaceState: readonly Workspace[] | null = null;
  let selectionKey: string | null = null;

  plugins.wireDeckAccess({
    workspaces: () => deck.getSnapshot().workspaces,
    roots: () => deck.workspaceRoots(),
    setPluginSlot: (wsId, workspaceInstance, pluginId, value) =>
      actions.setWorkspacePluginSlot(
        wsId,
        workspaceInstance,
        pluginId,
        value,
      ),
  });

  const reconcile = () => {
    if (disposed) return;
    const state = deck.getSnapshot();
    const current = state.workspaces.map(({ id, instance }) => ({
      id,
      instance,
    }));
    if (previousWorkspaceState !== state.workspaces) {
      for (const gone of closedWorkspaces(previousWorkspaces, current)) {
        plugins.pluginDeckEvents.emitWorkspaceClosed({ workspace: gone });
      }
      previousWorkspaces = current;
      previousWorkspaceState = state.workspaces;
      plugins.pluginDeckEvents.emitDeckChanged();
    }

    const active = findWorkspace(state.workspaces, state.activeId);
    const selectedPaneId = active
      ? (state.viewByWs[active.id]?.select ?? null)
      : null;
    const nextSelectionKey = active
      ? `${active.instance}\u0000${selectedPaneId ?? ""}`
      : "";
    if (selectionKey !== nextSelectionKey) {
      selectionKey = nextSelectionKey;
      if (active) {
        plugins.pluginDeckEvents.emitPaneSelected({
          workspace: { id: active.id, instance: active.instance },
          paneId: selectedPaneId,
        });
      }
    }
  };

  const unsubscribe = deck.subscribe(reconcile);
  reconcile();

  return {
    dispose() {
      if (disposed) return;
      disposed = true;
      unsubscribe();
      plugins.wireDeckAccess({
        workspaces: () => [],
        roots: () => new Map(),
        setPluginSlot: () => {},
      });
    },
  };
}
