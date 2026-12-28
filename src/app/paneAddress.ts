import type { Pane, Workspace } from "../domain/deck";

type Address = { readonly ws: Workspace; readonly pane: Pane };

// Deck updates replace the workspaces array. Share only the pane lookup for
// that version. A terminal, reporter pin or plan can change independently.
const panesByDeck = new WeakMap<readonly Workspace[], Map<string, Address>>();

export function paneAddress(workspaces: readonly Workspace[], paneId: string): Address | undefined {
  let panes = panesByDeck.get(workspaces);
  if (!panes) {
    panes = new Map<string, Address>();
    for (const workspace of workspaces) {
      for (const pane of workspace.panes) {
        const id = pane.id;
        if (!panes.has(id)) panes.set(id, { ws: workspace, pane });
      }
    }
    panesByDeck.set(workspaces, panes);
  }
  return panes.get(paneId);
}
